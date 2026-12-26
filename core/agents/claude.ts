import {
  query,
  type Options,
  type Query,
  type SDKUserMessage,
} from '@anthropic-ai/claude-agent-sdk';
import type { ProviderAdapter, ProviderTurn } from './types';
import { processLifetime, spawnProvider } from './process';
import { writablePath } from './paths';
import { createMessageStream } from './stream';

const STALE_SESSION_PATTERN =
  /no conversation found|session.*not found|could not find session|invalid session/i;

export function claudeOptions(turn: ProviderTurn): Options {
  const tools =
    turn.mode === 'ask'
      ? ['Read', 'Glob', 'Grep']
      : ['Read', 'Glob', 'Grep', 'Edit', 'Write', 'Bash'];

  return {
    cwd: turn.cwd,
    pathToClaudeCodeExecutable: turn.executable,
    systemPrompt: { type: 'preset', preset: 'claude_code' },
    ...(turn.sessionId ? { resume: turn.sessionId } : {}),
    persistSession: true,
    includePartialMessages: true,
    permissionMode: turn.mode === 'ask' ? 'default' : 'acceptEdits',
    tools,
    settingSources: ['user'],
    mcpServers: {},
    strictMcpConfig: true,

    // Enforce the tool boundary even when user settings contain allow rules.
    hooks: {
      PreToolUse: [
        {
          hooks: [
            async (input) => {
              if (input.hook_event_name !== 'PreToolUse') {
                return {};
              }
              // Commands can run checks or explicit Git requests, but must reach the
              // reviewer's approval UI even if their Claude settings allow them.
              if (turn.mode === 'apply' && input.tool_name === 'Bash') {
                return {
                  hookSpecificOutput: {
                    hookEventName: 'PreToolUse',
                    permissionDecision: 'ask',
                    permissionDecisionReason:
                      'Review this command before execution.',
                  },
                };
              }

              const toolInput = input.tool_input as {
                file_path?: unknown;
                path?: unknown;
              };

              // Glob and Grep default to the checkout when no path is given.
              const searching =
                input.tool_name === 'Glob' || input.tool_name === 'Grep';
              const target = searching ? toolInput?.path : toolInput?.file_path;
              const allowed =
                tools.includes(input.tool_name) &&
                ((searching && target === undefined) ||
                  (typeof target === 'string' &&
                    (await writablePath(turn.cwd, target))));

              return allowed
                ? {}
                : {
                    hookSpecificOutput: {
                      hookEventName: 'PreToolUse',
                      permissionDecision: 'deny',
                      permissionDecisionReason:
                        'Sift only allows review tools and edits inside this checkout, excluding Git metadata.',
                    },
                  };
            },
          ],
        },
      ],
    },

    canUseTool: async (name, input, options) => {
      // Ask may never grant expanded permissions. Apply can approve a request
      // only within the existing restricted tool surface.
      if (turn.mode === 'ask' || !tools.includes(name)) {
        return {
          behavior: 'deny',
          message: 'Not permitted in this Sift review.',
        };
      }

      if (name === 'Edit' || name === 'Write') {
        const filePath =
          typeof input.file_path === 'string' ? input.file_path : undefined;

        if (!(await writablePath(turn.cwd, filePath))) {
          return {
            behavior: 'deny',
            message: 'Edits must stay inside the checkout.',
          };
        }

        return { behavior: 'allow', updatedInput: input };
      }

      const allow = await turn.approve(
        { title: `Allow ${name}?`, detail: JSON.stringify(input, null, 2) },
        options.signal,
      );

      return allow
        ? { behavior: 'allow', updatedInput: input }
        : { behavior: 'deny', message: 'The reviewer declined this action.' };
    },
  };
}

type QueryFactory = (
  args: Parameters<typeof query>[0],
) => Pick<Query, typeof Symbol.asyncIterator | 'close'>;

async function runClaudeAttempt(makeQuery: QueryFactory, turn: ProviderTurn) {
  turn.signal.throwIfAborted();

  const controller = new AbortController();
  let releaseInput!: () => void;
  const inputDone = new Promise<void>((resolve) => {
    releaseInput = resolve;
  });

  async function* input(): AsyncGenerator<SDKUserMessage> {
    yield {
      type: 'user',
      session_id: turn.sessionId || '',
      parent_tool_use_id: null,
      message: { role: 'user', content: turn.prompt },
    };
    await inputDone;
  }

  let life: ReturnType<typeof processLifetime> | undefined;
  let stream: ReturnType<QueryFactory> | undefined;
  const abort = () => {
    controller.abort();
    releaseInput();
    stream?.close();
    void life?.stop();
  };
  turn.signal.addEventListener('abort', abort, { once: true });

  let stderr = '';
  let sessionId: string | undefined;
  let messageId = 'response';
  let emittedOutput = false;
  const messages = createMessageStream((event) => {
    emittedOutput = true;
    turn.emit(event);
  });

  try {
    stream = makeQuery({
      prompt: input(),
      options: {
        ...claudeOptions(turn),
        abortController: controller,
        spawnClaudeCodeProcess: (options) => {
          const child = spawnProvider(
            options.command,
            options.args,
            options.cwd || turn.cwd,
            options.env,
          );
          life = processLifetime(child);

          child.stderr.on('data', (data) => {
            stderr = (stderr + data).slice(-8000);
          });

          return child;
        },
      },
    });

    for await (const message of stream) {
      turn.signal.throwIfAborted();

      if (
        'session_id' in message &&
        message.session_id &&
        message.session_id !== sessionId
      ) {
        sessionId = message.session_id;
        await turn.saveSession(sessionId);
      }

      if (message.type === 'stream_event') {
        const e = message.event;

        if (e.type === 'message_start') {
          messageId = e.message.id;
        }

        if (e.type === 'content_block_delta' && e.delta.type === 'text_delta') {
          messages.append(`${messageId}:${e.index}`, e.delta.text);
        }
      }

      if (message.type === 'assistant') {
        message.message.content.forEach((block, index) => {
          if (block.type === 'text') {
            messages.set(`${message.message.id}:${index}`, block.text);
          }

          if (block.type === 'tool_use') {
            turn.emit({
              kind: 'activity',
              text: `${block.name}${(block.input as any)?.file_path ? ` · ${(block.input as any).file_path}` : ''}`,
            });
          }
        });
      }

      if (message.type === 'result') {
        if (message.is_error || message.subtype !== 'success') {
          const errors =
            'errors' in message ? message.errors.join('\n').trim() : '';

          throw new Error(
            `${errors || 'Claude did not complete the turn.'}${stderr ? `\n${stderr}` : ''}`,
          );
        }

        if (!sessionId) {
          throw new Error('Claude did not return a conversation ID.');
        }

        return;
      }
    }

    // Closing the stream on abort can end the loop quietly.
    turn.signal.throwIfAborted();

    throw new Error(
      `Claude exited without completing the turn.${stderr ? `\n${stderr}` : ''}`,
    );
  } catch (error) {
    if (
      turn.sessionId &&
      !turn.signal.aborted &&
      !emittedOutput &&
      STALE_SESSION_PATTERN.test(
        error instanceof Error ? error.message : String(error),
      )
    ) {
      return 'stale-session' as const;
    }

    throw error;
  } finally {
    turn.signal.removeEventListener('abort', abort);
    releaseInput();
    stream?.close();
    await life?.stop();
  }
}

export function claudeAdapter(
  makeQuery: QueryFactory = query,
): ProviderAdapter<'claude'> {
  return {
    id: 'claude',
    label: 'Claude Code',
    transport: 'agent-sdk',
    binaries: ['claude'],
    installHint: 'Install its CLI',
    capabilities: { resume: true, approvals: true, streaming: true },

    async run(turn) {
      const outcome = await runClaudeAttempt(makeQuery, turn);

      if (outcome === 'stale-session') {
        await runClaudeAttempt(makeQuery, { ...turn, sessionId: undefined });
      }
    },
  };
}

export const claude = claudeAdapter();
