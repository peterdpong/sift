import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  mkdtemp,
  rm,
  writeFile,
  readFile,
  symlink,
  chmod,
} from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import type { Options, SDKMessage } from '@anthropic-ai/claude-agent-sdk';
import { AgentRunner } from '../core/agents/runner';
import { createSampleRepo } from './sample-repo';
import { runGitText as git } from '../core/git';
import { claude, claudeAdapter, claudeOptions } from '../core/agents/claude';
import type { ProviderTurn } from '../core/agents/types';
import { writeFakeCodex } from './fake-codex';

async function until(condition: () => boolean) {
  for (let i = 0; i < 250; i++) {
    if (condition()) {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  assert.fail('Timed out waiting for provider');
}

async function fixture(
  t: any,
  source = "text('Hello'); complete();",
  setup = '',
) {
  const root = await mkdtemp(path.join(tmpdir(), 'sift-provider-'));
  const repo = await createSampleRepo(path.join(root, 'repo'));
  const binary = path.join(root, 'codex');
  await writeFakeCodex(binary, source, setup);
  const old = process.env.SIFT_CODEX_PATH;
  process.env.SIFT_CODEX_PATH = binary;
  t.after(async () => {
    if (old === undefined) {
      delete process.env.SIFT_CODEX_PATH;
    } else {
      process.env.SIFT_CODEX_PATH = old;
    }
    await rm(root, { recursive: true, force: true });
  });
  const request = {
    review: { repo, base: 'main', head: 'HEAD' },
    provider: 'codex' as const,
    mode: 'ask' as const,
    question: 'Explain this diff',
  };
  return { root, repo, binary, request };
}

test('Codex resumes a thread across runners, and other questions start their own conversation', async (t) => {
  const { repo, request } = await fixture(t);
  const ask = async (extra: { threadId?: string } = {}) => {
    const run = await new AgentRunner().start({ ...request, ...extra });
    await until(() => run.status !== 'running');
    assert.equal(run.status, 'completed');
    // The final save adds the finished turn to the run's thread.
    await until(() => run.thread?.turns.at(-1)?.status === 'completed');
    return run;
  };
  const run = await ask();
  assert.ok(run.sessionId);
  const threadId = run.thread!.id;
  const followUp = await ask({ threadId });
  assert.equal(followUp.sessionId, run.sessionId);
  assert.equal(followUp.thread?.turns.length, 2);
  const unrelated = await ask();
  assert.notEqual(unrelated.thread?.id, threadId);
  assert.notEqual(unrelated.sessionId, run.sessionId);
  await git(repo, [
    '-c',
    'user.name=Test',
    '-c',
    'user.email=test@example.invalid',
    'commit',
    '--allow-empty',
    '-m',
    'new revision',
  ]);
  await assert.rejects(ask({ threadId }), /earlier revision/);
});

test('Codex handles early deltas, ignores other turns, and replaces partial messages', async (t) => {
  const { request } = await fixture(
    t,
    `
    event('turn/completed', { turn: { id: 'other-turn', status: 'failed' } });
    event('item/agentMessage/delta', { itemId: 'message-fixture', delta: 'Hel' });
    event('item/agentMessage/delta', { itemId: 'message-fixture', delta: 'lo' });
    text('Hello!'); complete();`,
    'globalThis.early = true;',
  );
  const run = await new AgentRunner().start(request);
  await until(() => run.status !== 'running');
  assert.equal(run.status, 'completed');
  assert.deepEqual(
    run.events.filter((e) => e.kind === 'message').map((e) => e.text),
    ['Hello!'],
  );
});

test('Ask denies permission escalation, and unknown interactions receive an error', async (t) => {
  const { request } = await fixture(
    t,
    `
    globalThis.onReply = reply => {
      if (reply.id === 'approval') { assert.equal(reply.result.decision, 'decline'); send({ id: 'unknown', method: 'future/interaction', params: { threadId, turnId } }); }
      else { assert.equal(reply.error.code, -32601); text('Denied safely'); complete(); }
    };
    send({ id: 'approval', method: 'item/commandExecution/requestApproval', params: { threadId, turnId, command: 'touch forbidden' } });`,
  );
  const run = await new AgentRunner().start(request);
  await until(() => run.status !== 'running');
  assert.equal(run.status, 'completed');
  assert.equal(run.approvals.length, 0);
});

test('Apply approvals are scoped to their run, wait for a decision, and cancel cleanly', async (t) => {
  const { request, repo } = await fixture(
    t,
    `
    globalThis.onReply = reply => { text(reply.result.decision); complete(); };
    send({ id: 'approval', method: 'item/commandExecution/requestApproval', params: { threadId, turnId, command: 'npm test', reason: 'Needs access' } });`,
  );
  const { inspect } = await import('../core/git');
  const { addComment, readReviewState } = await import('../core/review-state');
  await addComment(
    await inspect(request.review),
    {
      scope: 'lines',
      path: 'src/lib/retry.ts',
      side: 'additions',
      start: 4,
      end: 6,
    },
    'Handle cancellation',
  );
  const runner = new AgentRunner();
  const run = await runner.start({
    review: request.review,
    provider: request.provider,
    mode: 'apply',
  });
  await until(() => run.approvals.length > 0);
  assert.equal(run.status, 'running');
  assert.throws(
    () => runner.respondToApproval('another-run', run.approvals[0].id, true),
    /no longer pending/,
  );
  const id = run.approvals[0].id;
  runner.respondToApproval(run.id, id, true);
  assert.throws(
    () => runner.respondToApproval(run.id, id, true),
    /no longer pending/,
  );
  await until(() => run.status !== 'running');
  assert.equal(run.status, 'completed');
  assert.ok(run.events.some((e) => e.text === 'accept'));
  await addComment(
    await inspect(request.review),
    {
      scope: 'lines',
      path: 'src/lib/retry.ts',
      side: 'additions',
      start: 4,
      end: 6,
    },
    'Second request',
  );
  const stopped = await runner.start({
    review: request.review,
    provider: request.provider,
    mode: 'apply',
  });
  await until(() => stopped.approvals.length > 0);
  runner.cancel(stopped.id);
  await until(() => stopped.status !== 'running');
  assert.equal(stopped.status, 'cancelled');
  assert.equal(stopped.approvals.length, 0);
  assert.equal(
    (await readReviewState(await inspect({ repo, base: 'main' }))).comments.at(
      -1,
    )?.status,
    'queued',
  );
});

test('provider exit without completion fails the turn', async (t) => {
  const { request } = await fixture(t, "text('Partial'); process.exit(0);");
  const run = await new AgentRunner().start(request);
  await until(() => run.status !== 'running');
  assert.equal(run.status, 'failed');
  assert.ok(run.events.some((e) => e.kind === 'error'));
});

function context(
  cwd: string,
  overrides: Partial<ProviderTurn> = {},
): ProviderTurn {
  return {
    cwd,
    executable: '/unused/claude',
    mode: 'ask',
    prompt: 'Explain',
    signal: new AbortController().signal,
    emit() {},
    async saveSession() {},
    async approve() {
      return false;
    },
    ...overrides,
  };
}

test('Claude SDK receives resume options, streams one message, and requires successful result', async () => {
  let options: Options | undefined;
  let closed = false;
  let saved = '';
  const events: any[] = [];
  const session = randomUUID();
  const adapter = claudeAdapter((args) => {
    options = args.options;
    return {
      close() {
        closed = true;
      },
      async *[Symbol.asyncIterator]() {
        yield {
          type: 'assistant',
          session_id: session,
          message: {
            id: 'message',
            content: [{ type: 'text', text: 'Answer' }],
          },
        } as SDKMessage;
        yield {
          type: 'result',
          subtype: 'success',
          is_error: false,
          session_id: session,
        } as SDKMessage;
      },
    };
  });
  await adapter.run(
    context('/tmp', {
      sessionId: session,
      emit(e) {
        events.push(e);
      },
      async saveSession(id) {
        saved = id;
      },
    }),
  );
  assert.equal(options?.resume, session);
  assert.equal(options?.pathToClaudeCodeExecutable, '/unused/claude');
  assert.equal(saved, session);
  assert.equal(closed, true);
  assert.equal(events[0].text, 'Answer');
  const incomplete = claudeAdapter(() => ({
    close() {},
    async *[Symbol.asyncIterator]() {},
  }));
  await assert.rejects(incomplete.run(context('/tmp')), /without completing/);
  const failed = claudeAdapter(() => ({
    close() {},
    async *[Symbol.asyncIterator]() {
      yield {
        type: 'result',
        subtype: 'error_during_execution',
        is_error: true,
        errors: ['provider rejected'],
        session_id: session,
      } as SDKMessage;
    },
  }));
  await assert.rejects(failed.run(context('/tmp')), /provider rejected/);
});

test('Claude tool policy rejects writes in Ask and symlink/outside/Git writes in Apply', async (t) => {
  const root = await mkdtemp(path.join(tmpdir(), 'sift-policy-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  await symlink(tmpdir(), path.join(root, 'outside'));
  await symlink(
    path.join(tmpdir(), `missing-${randomUUID()}`),
    path.join(root, 'dangling'),
  );
  const ask = claudeOptions(context(root));
  const apply = claudeOptions(context(root, { mode: 'apply' }));
  assert.deepEqual(ask.tools, ['Read', 'Glob', 'Grep']);
  assert.equal(ask.strictMcpConfig, true);
  assert.deepEqual(apply.mcpServers, {});
  const hook = async (options: Options, file: string) =>
    options.hooks!.PreToolUse![0].hooks[0](
      {
        hook_event_name: 'PreToolUse',
        tool_name: 'Write',
        tool_input: { file_path: file },
        session_id: 's',
        cwd: root,
        transcript_path: '',
        tool_use_id: 't',
      },
      't',
      { signal: new AbortController().signal },
    );
  for (const file of [
    '../escape',
    'outside/new-file',
    'dangling/new-file',
    '.git/config',
  ]) {
    assert.equal(
      ((await hook(apply, file)) as any).hookSpecificOutput.permissionDecision,
      'deny',
    );
  }
  assert.deepEqual(await hook(apply, 'src/new.ts'), {});
  assert.equal(
    ((await hook(ask, 'src/new.ts')) as any).hookSpecificOutput
      .permissionDecision,
    'deny',
  );

  // Reads and searches are held to the checkout too.
  const readHook = async (tool: string, toolInput: Record<string, unknown>) =>
    ask.hooks!.PreToolUse![0].hooks[0](
      {
        hook_event_name: 'PreToolUse',
        tool_name: tool,
        tool_input: toolInput,
        session_id: 's',
        cwd: root,
        transcript_path: '',
        tool_use_id: 't',
      },
      't',
      { signal: new AbortController().signal },
    );
  const denied = (result: unknown) =>
    (result as any).hookSpecificOutput?.permissionDecision === 'deny';
  assert.deepEqual(await readHook('Read', { file_path: 'src/a.ts' }), {});
  assert.deepEqual(await readHook('Glob', { pattern: '**/*.ts' }), {});
  assert.deepEqual(await readHook('Grep', { pattern: 'x', path: 'src' }), {});
  assert.ok(denied(await readHook('Read', { file_path: '/etc/passwd' })));
  assert.ok(denied(await readHook('Read', { file_path: 'outside/secret' })));
  assert.ok(denied(await readHook('Read', { file_path: '.git/config' })));
  assert.ok(denied(await readHook('Read', {})));
  assert.ok(denied(await readHook('Grep', { pattern: 'x', path: '..' })));
  assert.ok(denied(await readHook('Glob', { pattern: '*', path: tmpdir() })));

  // canUseTool auto-accepts in-checkout edits without prompting and denies escapes.
  let prompts = 0;
  const applyAuto = claudeOptions(
    context(root, {
      mode: 'apply',
      async approve() {
        prompts++;
        return true;
      },
    }),
  );
  const allowResult = await applyAuto.canUseTool!(
    'Edit',
    { file_path: 'src/new.ts' },
    { signal: new AbortController().signal, toolUseID: 't1', requestId: 'r1' },
  );
  assert.equal(allowResult?.behavior, 'allow');
  assert.equal(prompts, 0);
  const denyResult = await applyAuto.canUseTool!(
    'Edit',
    { file_path: '../escape' },
    { signal: new AbortController().signal, toolUseID: 't2', requestId: 'r2' },
  );
  assert.equal(denyResult?.behavior, 'deny');
  assert.equal(prompts, 0);
});

test('Claude reports aborts as aborts and never throws an empty error', async () => {
  const controller = new AbortController();
  const aborted = claudeAdapter(() => {
    let release!: () => void;
    const closed = new Promise<void>((resolve) => (release = resolve));
    return {
      close() {
        release();
      },
      async *[Symbol.asyncIterator]() {
        controller.abort();
        await closed;
      },
    };
  });
  await assert.rejects(
    aborted.run(context('/tmp', { signal: controller.signal })),
    (error: any) => error.name === 'AbortError',
  );

  const empty = claudeAdapter(() => ({
    close() {},
    async *[Symbol.asyncIterator]() {
      yield {
        type: 'result',
        subtype: 'error_during_execution',
        is_error: true,
        errors: [] as string[],
        session_id: 's',
      } as SDKMessage;
    },
  }));
  await assert.rejects(empty.run(context('/tmp')), /did not complete the turn/);
});

test('Claude falls back to a fresh session when resume fails with a missing session error', async () => {
  const resumedOptions: Array<string | undefined> = [];
  const freshSession = randomUUID();
  const adapter = claudeAdapter((args) => {
    resumedOptions.push(args.options?.resume);
    return {
      close() {},
      async *[Symbol.asyncIterator]() {
        if (args.options?.resume) {
          yield {
            type: 'result',
            subtype: 'error_during_execution',
            is_error: true,
            errors: ['No conversation found with session ID'],
            session_id: args.options.resume,
          } as SDKMessage;
          return;
        }
        yield {
          type: 'assistant',
          session_id: freshSession,
          message: {
            id: 'message',
            content: [{ type: 'text', text: 'Recovered' }],
          },
        } as SDKMessage;
        yield {
          type: 'result',
          subtype: 'success',
          is_error: false,
          session_id: freshSession,
        } as SDKMessage;
      },
    };
  });
  let saved = '';
  await adapter.run(
    context('/tmp', {
      sessionId: 'stale-session-id',
      async saveSession(id) {
        saved = id;
      },
    }),
  );
  assert.deepEqual(resumedOptions, ['stale-session-id', undefined]);
  assert.equal(saved, freshSession);
});

test('Claude commands always request review approval, including explicit Git operations', async () => {
  const signal = new AbortController().signal;
  let allowed = false;
  const requests: string[] = [];
  const options = claudeOptions(
    context('/tmp', {
      mode: 'apply',
      async approve(request) {
        requests.push(request.detail);
        return allowed;
      },
    }),
  );
  assert.ok((options.tools as string[]).includes('Bash'));
  const input = { command: 'git commit -am "Requested change"' };
  const hook = await options.hooks!.PreToolUse![0].hooks[0](
    {
      hook_event_name: 'PreToolUse',
      tool_name: 'Bash',
      tool_input: input,
      session_id: 's',
      cwd: '/tmp',
      transcript_path: '',
      tool_use_id: 't',
    },
    't',
    { signal },
  );
  assert.equal((hook as any).hookSpecificOutput.permissionDecision, 'ask');
  assert.equal(
    (
      await options.canUseTool!('Bash', input, {
        signal,
        toolUseID: 't',
        requestId: 't',
      })
    )?.behavior,
    'deny',
  );
  allowed = true;
  assert.equal(
    (
      await options.canUseTool!('Bash', input, {
        signal,
        toolUseID: 'u',
        requestId: 'u',
      })
    )?.behavior,
    'allow',
  );
  assert.equal(requests.length, 2);
  const ask = claudeOptions(context('/tmp'));
  assert.equal(
    (
      await ask.canUseTool!('Bash', input, {
        signal,
        toolUseID: 'v',
        requestId: 'v',
      })
    )?.behavior,
    'deny',
  );
});

test(
  'official Claude SDK talks to the configured local executable over its real protocol',
  { timeout: 15000 },
  async (t) => {
    const root = await mkdtemp(path.join(tmpdir(), 'sift-sdk-'));
    t.after(() => rm(root, { recursive: true, force: true }));
    const binary = path.join(root, 'claude');
    const session = randomUUID();
    await writeFile(
      binary,
      `#!${process.execPath}
const fs = require('node:fs');
fs.writeFileSync(${JSON.stringify(path.join(root, 'args.json'))}, JSON.stringify(process.argv));
const send = value => console.log(JSON.stringify(value));
require('node:readline').createInterface({ input: process.stdin }).on('line', line => {
 const m = JSON.parse(line);
 if (m.type === 'control_request') send({ type: 'control_response', response: { subtype: 'success', request_id: m.request_id, response: { commands: [], models: [], account: {} } } });
 if (m.type === 'user') {
  send({ type: 'assistant', uuid: 'a', session_id: ${JSON.stringify(session)}, parent_tool_use_id: null, message: { id: 'message', type: 'message', role: 'assistant', model: 'fixture', content: [{ type: 'text', text: 'SDK connected' }], stop_reason: 'end_turn', stop_sequence: null, usage: { input_tokens: 0, output_tokens: 0 } } });
  send({ type: 'result', subtype: 'success', is_error: false, result: 'SDK connected', session_id: ${JSON.stringify(session)}, uuid: 'b', duration_ms: 1, duration_api_ms: 0, num_turns: 1, total_cost_usd: 0, usage: {}, modelUsage: {}, permission_denials: [] });
 }
});`,
    );
    await chmod(binary, 0o755);
    const events: string[] = [];
    let saved = '';
    await claude.run(
      context(root, {
        executable: binary,
        emit(e) {
          events.push(e.text);
        },
        async saveSession(id) {
          saved = id;
        },
      }),
    );
    assert.equal(saved, session);
    assert.ok(events.includes('SDK connected'));
    const args: string[] = JSON.parse(
      await readFile(path.join(root, 'args.json'), 'utf8'),
    );
    assert.ok(args.includes('--strict-mcp-config'));
    assert.ok(
      args.includes('--tools=Read,Glob,Grep') ||
        (args.includes('--tools') && args.includes('Read,Glob,Grep')),
      JSON.stringify(args),
    );
  },
);
