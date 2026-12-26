import { CLIENT_INFO, type ProviderAdapter, type ProviderTurn } from './types';
import { StdioRpc, type RpcMessage } from './rpc';
import {
  checkWritablePaths,
  extractFilePaths,
  type FilePathInput,
} from './paths';
import { createMessageStream } from './stream';

const ACP_PROTOCOL_VERSION = 1;
const MUTATING_KINDS = new Set(['edit', 'delete', 'move']);

type PermissionOption = {
  optionId: string;
  name?: string;
  kind?: string;
};

type ToolCallInfo = {
  toolCallId?: string;
  title?: string;
  name?: string;
  kind?: string;
  status?: string;
  locations?: Array<{ path?: string; line?: number }>;
  rawInput?: FilePathInput | string | null;
};

export function antigravityArgs(executablePath: string): string[] {
  const base = (executablePath.split(/[/\\]/).pop() || '').toLowerCase();
  return base === 'agy' || base === 'agy.exe' || base === 'agy.cmd'
    ? ['acp']
    : [];
}

function selectOutcome(
  options: PermissionOption[] | undefined,
  preferredKinds: string[],
) {
  for (const kind of preferredKinds) {
    const match = options?.find(
      (option) => option.kind === kind && typeof option.optionId === 'string',
    );
    if (match) {
      return { outcome: 'selected' as const, optionId: match.optionId };
    }
  }
  return { outcome: 'cancelled' as const };
}

function toolCallPaths({ rawInput, locations }: ToolCallInfo) {
  return extractFilePaths(
    typeof rawInput === 'string' ? undefined : rawInput,
    locations,
  );
}

function formatApprovalDetail(toolCall: ToolCallInfo) {
  const parts: string[] = [];
  if (toolCall.kind) {
    parts.push(`Kind: ${toolCall.kind}`);
  }
  const paths = toolCallPaths(toolCall);
  if (paths.length) {
    parts.push(`Paths: ${paths.join(', ')}`);
  }
  if (toolCall.rawInput !== undefined) {
    parts.push(
      typeof toolCall.rawInput === 'string'
        ? toolCall.rawInput
        : JSON.stringify(toolCall.rawInput, null, 2),
    );
  }
  return parts.join('\n') || toolCall.title || 'Agent requested permission.';
}

async function configureMode(
  rpc: StdioRpc,
  sessionId: string,
  sessionResult: any,
  mode: ProviderTurn['mode'],
) {
  const preferred = mode === 'ask' ? ['plan', 'ask'] : ['default'];
  const modes = sessionResult?.modes;
  if (modes && Array.isArray(modes.availableModes)) {
    const target = preferred.find((id) =>
      modes.availableModes.some((entry: any) => entry?.id === id),
    );
    if (target && modes.currentModeId !== target) {
      await rpc.request('session/set_mode', { sessionId, modeId: target });
    }
    return;
  }
  const configOptions = sessionResult?.configOptions;
  if (Array.isArray(configOptions)) {
    const modeConfig = configOptions.find(
      (option: any) => option?.category === 'mode' && option?.id,
    );
    if (modeConfig && Array.isArray(modeConfig.options)) {
      const target = preferred.find((id) =>
        modeConfig.options.some((entry: any) => entry?.value === id),
      );
      if (target && modeConfig.currentValue !== target) {
        await rpc.request('session/set_config_option', {
          sessionId,
          configId: modeConfig.id,
          value: target,
        });
      }
    }
  }
}

export const antigravity: ProviderAdapter<'antigravity'> = {
  id: 'antigravity',
  label: 'Antigravity',
  transport: 'acp',
  binaries: ['agy', 'antigravity-acp'],
  installHint: 'Install the Antigravity CLI (agy) or antigravity-acp',
  capabilities: { resume: true, approvals: true, streaming: true },
  run: runAntigravity,
};

async function runAntigravity(turn: ProviderTurn) {
  turn.signal.throwIfAborted();
  const rpc = new StdioRpc(
    turn.executable,
    antigravityArgs(turn.executable),
    turn.cwd,
    { name: antigravity.label, jsonrpc: '2.0' },
  );
  let sessionId: string | undefined;
  let replaying = false;
  let activePrompt = false;
  let messageIndex = 0;
  let currentMessageId: string | undefined;
  const stream = createMessageStream(turn.emit);
  const tools = new Map<string, ToolCallInfo>();

  const handlePermission = async (message: RpcMessage) => {
    const p = message.params || {};
    const options: PermissionOption[] | undefined = Array.isArray(p.options)
      ? p.options
      : undefined;
    const allow = () =>
      rpc.reply(message.id, {
        outcome: selectOutcome(options, ['allow_once', 'allow_always']),
      });
    const deny = () =>
      rpc.reply(message.id, {
        outcome: selectOutcome(options, ['reject_once', 'reject_always']),
      });
    if (turn.mode !== 'apply' || !sessionId || p.sessionId !== sessionId) {
      deny();
      return;
    }
    const rawToolCall: ToolCallInfo = p.toolCall || {};
    const toolCall: ToolCallInfo = {
      ...(rawToolCall.toolCallId ? tools.get(rawToolCall.toolCallId) : {}),
      ...rawToolCall,
    };
    const paths = toolCallPaths(toolCall);
    if (toolCall.kind && MUTATING_KINDS.has(toolCall.kind) && paths.length) {
      const check = await checkWritablePaths(turn.cwd, paths);
      if (!check.ok) {
        turn.emit({
          kind: 'activity',
          text: `Blocked edit outside checkout: ${check.blockedPath}`,
        });
        deny();
        return;
      }
      allow();
      return;
    }
    try {
      const approved = await turn.approve(
        {
          title:
            toolCall.title ||
            (toolCall.kind ? `Allow ${toolCall.kind}?` : 'Allow agent action?'),
          detail: formatApprovalDetail(toolCall),
        },
        turn.signal,
      );
      if (approved) {
        allow();
      } else {
        deny();
      }
    } catch {
      deny();
    }
  };

  rpc.onMessage = (message) => {
    const p = message.params || {};
    if (message.id !== undefined) {
      if (message.method !== 'session/request_permission') {
        rpc.replyUnsupported(message, turn.emit);
        return;
      }
      void handlePermission(message);
      return;
    }
    if (
      message.method !== 'session/update' ||
      !activePrompt ||
      replaying ||
      !sessionId ||
      p.sessionId !== sessionId
    ) {
      return;
    }
    const update = p.update || {};
    if (update.sessionUpdate === 'agent_message_chunk') {
      const chunk =
        update.content?.type === 'text' &&
        typeof update.content.text === 'string'
          ? update.content.text
          : '';
      if (!chunk) {
        return;
      }
      const id =
        typeof update.messageId === 'string' && update.messageId
          ? update.messageId
          : (currentMessageId ||= `response:${messageIndex}`);
      stream.append(id, chunk);
    }
    if (update.sessionUpdate === 'tool_call') {
      currentMessageId = undefined;
      messageIndex++;
      if (typeof update.toolCallId === 'string' && update.toolCallId) {
        tools.set(update.toolCallId, {
          toolCallId: update.toolCallId,
          title: update.title,
          name: update.name,
          kind: update.kind,
          status: update.status,
          locations: update.locations,
          rawInput: update.rawInput,
        });
      }
      const label = update.title || update.name || update.kind || 'Tool call';
      turn.emit({ kind: 'activity', text: label });
    }
    if (update.sessionUpdate === 'tool_call_update') {
      const existing =
        typeof update.toolCallId === 'string'
          ? tools.get(update.toolCallId)
          : undefined;
      if (existing) {
        tools.set(update.toolCallId, {
          ...existing,
          ...(update.title !== undefined ? { title: update.title } : {}),
          ...(update.kind !== undefined ? { kind: update.kind } : {}),
          ...(update.status !== undefined ? { status: update.status } : {}),
          ...(update.locations !== undefined
            ? { locations: update.locations }
            : {}),
          ...(update.rawInput !== undefined
            ? { rawInput: update.rawInput }
            : {}),
        });
      }
      if (update.status === 'failed') {
        const label =
          update.title || existing?.title || existing?.name || 'Tool call';
        turn.emit({ kind: 'activity', text: `${label} (failed)` });
      }
    }
  };

  const abort = () => {
    if (sessionId && activePrompt) {
      const currentSession = sessionId;
      rpc.cancelWithGrace(() =>
        rpc.send({
          method: 'session/cancel',
          params: { sessionId: currentSession },
        }),
      );
      return;
    }
    rpc.cancelWithGrace();
  };
  turn.signal.addEventListener('abort', abort, { once: true });

  try {
    const init = await rpc.request('initialize', {
      protocolVersion: ACP_PROTOCOL_VERSION,
      clientCapabilities: {
        fs: { readTextFile: false, writeTextFile: false },
        terminal: false,
      },
      clientInfo: CLIENT_INFO,
    });
    const capabilities = init?.agentCapabilities || {};
    const canResume = Boolean(capabilities.sessionCapabilities?.resume);
    const canLoad = Boolean(capabilities.loadSession);

    let sessionResult: any;
    if (turn.sessionId && (canResume || canLoad)) {
      try {
        if (canResume) {
          sessionResult = await rpc.request('session/resume', {
            sessionId: turn.sessionId,
            cwd: turn.cwd,
            mcpServers: [],
          });
          sessionId = sessionResult?.sessionId || turn.sessionId;
        } else {
          replaying = true;
          try {
            sessionResult = await rpc.request('session/load', {
              sessionId: turn.sessionId,
              cwd: turn.cwd,
              mcpServers: [],
            });
            sessionId = sessionResult?.sessionId || turn.sessionId;
          } finally {
            replaying = false;
          }
        }
      } catch (error) {
        if (turn.signal.aborted || rpc.failed) {
          throw error;
        }
        // Saved session may no longer exist on the server; start a fresh one.
        sessionId = undefined;
      }
    }
    if (!sessionId) {
      sessionResult = await rpc.request('session/new', {
        cwd: turn.cwd,
        mcpServers: [],
      });
      sessionId = sessionResult?.sessionId;
    }
    if (!sessionId) {
      throw new Error('Antigravity did not return a conversation ID.');
    }
    await turn.saveSession(sessionId);
    await configureMode(rpc, sessionId, sessionResult, turn.mode);

    activePrompt = true;
    const result = await rpc.request(
      'session/prompt',
      {
        sessionId,
        prompt: [{ type: 'text', text: turn.prompt }],
      },
      0,
    );
    if (result?.stopReason === 'end_turn') {
      return;
    }
    if (result?.stopReason === 'cancelled') {
      throw new Error('Agent cancelled.');
    }
    if (result?.stopReason === 'refusal') {
      throw new Error('Antigravity refused the request.');
    }
    throw new Error(
      `Antigravity turn ${result?.stopReason || 'did not complete'}.`,
    );
  } finally {
    activePrompt = false;
    turn.signal.removeEventListener('abort', abort);
    await rpc.close();
  }
}
