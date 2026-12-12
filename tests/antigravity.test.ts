import { test, type TestContext } from 'node:test';
import assert from 'node:assert/strict';
import {
  mkdtemp,
  rm,
  readFile,
  writeFile,
  mkdir,
  symlink,
} from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { antigravity, antigravityArgs } from '../core/agents/antigravity';
import { executable, providers } from '../core/agents';
import { AgentRunner } from '../core/agents/runner';
import type { ProviderTurn } from '../core/agents/types';
import { writeFakeAntigravity } from './fake-antigravity';
import { createSampleRepo } from './sample-repo';

async function fixture(
  t: TestContext,
  source: string,
  setup = '',
  binaryName = 'antigravity-acp',
) {
  const cwd = await mkdtemp(path.join(tmpdir(), 'sift-antigravity-'));
  t.after(() => rm(cwd, { recursive: true, force: true }));
  const bin = path.join(cwd, binaryName);
  await writeFakeAntigravity(bin, source, setup);
  const turn: ProviderTurn = {
    cwd,
    executable: bin,
    mode: 'ask',
    prompt: 'Explain this diff',
    signal: new AbortController().signal,
    emit() {},
    async saveSession() {},
    async approve() {
      return false;
    },
  };
  return { cwd, turn };
}

async function until(condition: () => boolean) {
  for (let i = 0; i < 250; i++) {
    if (condition()) {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  assert.fail('Timed out waiting for Antigravity provider');
}

test('antigravityArgs uses acp subcommand for agy and no args for standalone binary', () => {
  assert.deepEqual(antigravityArgs('/Users/me/.local/bin/agy'), ['acp']);
  assert.deepEqual(antigravityArgs('C:\\bin\\agy.exe'), ['acp']);
  assert.deepEqual(antigravityArgs('/usr/local/bin/antigravity-acp'), []);
  assert.deepEqual(antigravityArgs('/opt/bin/agy_acp_server'), []);
});

test('executable discovers agy and antigravity-acp via PATH or SIFT_ANTIGRAVITY_PATH', async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), 'sift-agy-bin-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const oldOverride = process.env.SIFT_ANTIGRAVITY_PATH;
  const oldPath = process.env.PATH;
  t.after(() => {
    if (oldOverride === undefined) {
      delete process.env.SIFT_ANTIGRAVITY_PATH;
    } else {
      process.env.SIFT_ANTIGRAVITY_PATH = oldOverride;
    }
    process.env.PATH = oldPath;
  });

  const standalone = path.join(dir, 'antigravity-acp');
  await writeFakeAntigravity(standalone, 'finish();');
  process.env.SIFT_ANTIGRAVITY_PATH = standalone;
  assert.equal(await executable('antigravity'), path.resolve(standalone));

  delete process.env.SIFT_ANTIGRAVITY_PATH;
  process.env.PATH = dir;
  assert.equal(await executable('antigravity'), path.resolve(standalone));

  const cli = path.join(dir, 'agy');
  await writeFakeAntigravity(cli, 'finish();');
  assert.equal(await executable('antigravity'), path.resolve(cli));
});

test('Antigravity starts and resumes sessions, streams chunks, tracks tools, and ignores other sessions', async (t) => {
  const argsFile = path.join(tmpdir(), `sift-agy-args-${Date.now()}.json`);
  const modesFile = path.join(tmpdir(), `sift-agy-modes-${Date.now()}.json`);
  t.after(() =>
    Promise.all([
      rm(argsFile, { force: true }),
      rm(modesFile, { force: true }),
    ]),
  );
  const { turn } = await fixture(
    t,
    `
    chunk('Hel', 'm1');
    chunk('lo', 'm1');
    chunk('Wrong session', 'm-wrong', 'other-session');
    toolCall('tc1', { title: 'Reading src/app.ts', kind: 'read' });
    toolUpdate('tc1', { status: 'completed' });
    chunk('Done.');
    finish();`,
    `fs.writeFileSync(${JSON.stringify(argsFile)}, JSON.stringify(process.argv.slice(2)));
    const seenModes = [];
    globalThis.onSetMode = params => { seenModes.push(params.modeId); fs.writeFileSync(${JSON.stringify(modesFile)}, JSON.stringify(seenModes)); };`,
    'agy',
  );
  let saved = '';
  const events: Array<{ kind: string; id?: string; text: string }> = [];
  turn.saveSession = async (id) => {
    saved = id;
  };
  turn.emit = (event) => events.push(event);
  await antigravity.run(turn);

  assert.deepEqual(JSON.parse(await readFile(argsFile, 'utf8')), ['acp']);
  assert.deepEqual(JSON.parse(await readFile(modesFile, 'utf8')), ['plan']);
  assert.ok(saved);
  assert.ok(events.some((e) => e.kind === 'message' && e.text === 'Hello'));
  assert.ok(events.some((e) => e.kind === 'message' && e.text === 'Done.'));
  assert.ok(
    events.some(
      (e) => e.kind === 'activity' && e.text === 'Reading src/app.ts',
    ),
  );
  assert.ok(!events.some((e) => e.text.includes('Wrong session')));

  const first = saved;
  await antigravity.run({ ...turn, sessionId: first });
  assert.equal(saved, first);
});

test('Antigravity suppresses history replay during session/load and falls back to session/new on stale resume', async (t) => {
  const { turn: loadTurn } = await fixture(
    t,
    `chunk('Fresh answer'); finish();`,
    `capabilities = { loadSession: true };
    globalThis.onLoad = () => { chunk('Replayed old answer', 'old'); };`,
  );
  const emitted: string[] = [];
  loadTurn.emit = (event) => emitted.push(event.text);
  await antigravity.run({ ...loadTurn, sessionId: 'sess-existing' });
  assert.ok(emitted.includes('Fresh answer'));
  assert.ok(!emitted.includes('Replayed old answer'));

  const { turn: staleTurn } = await fixture(
    t,
    `chunk('Recovered'); finish();`,
    `globalThis.onResume = () => false;`,
  );
  let saved = '';
  staleTurn.saveSession = async (id) => {
    saved = id;
  };
  await antigravity.run({ ...staleTurn, sessionId: 'sess-stale' });
  assert.ok(saved && saved !== 'sess-stale');
});

test('Ask declines permissions; Apply auto-accepts in-checkout edits, blocks escapes, and prompts for shell commands', async (t) => {
  const outside = await mkdtemp(path.join(tmpdir(), 'sift-agy-outside-'));
  t.after(() => rm(outside, { recursive: true, force: true }));

  const { cwd, turn } = await fixture(
    t,
    `
    globalThis.onReply = reply => {
      if (reply.id === 100) {
        chunk('edit:' + JSON.stringify(reply.result.outcome));
        send({
          id: 101,
          method: 'session/request_permission',
          params: {
            sessionId,
            toolCall: { toolCallId: 't-cmd', title: 'Run npm test', kind: 'execute', rawInput: { command: 'npm test' } },
            options: [
              { optionId: 'allow-once', name: 'Allow once', kind: 'allow_once' },
              { optionId: 'reject-once', name: 'Reject once', kind: 'reject_once' }
            ]
          }
        });
      } else if (reply.id === 101) {
        chunk('cmd:' + JSON.stringify(reply.result.outcome));
        send({ id: 102, method: 'fs/read_text_file', params: { path: 'a.ts' } });
      } else if (reply.id === 102) {
        assert.equal(reply.error.code, -32601);
        finish();
      }
    };
    send({
      id: 100,
      method: 'session/request_permission',
      params: {
        sessionId,
        toolCall: { toolCallId: 't1', title: 'Edit src/app.ts', kind: 'edit', locations: [{ path: 'src/app.ts' }] },
        options: [
          { optionId: 'allow-once', name: 'Allow once', kind: 'allow_once' },
          { optionId: 'reject-once', name: 'Reject once', kind: 'reject_once' }
        ]
      }
    });`,
  );

  let approvalCalls = 0;
  const output: string[] = [];
  turn.approve = async () => {
    approvalCalls++;
    return true;
  };
  turn.emit = (event) => output.push(event.text);

  await antigravity.run(turn);
  assert.equal(approvalCalls, 0);
  assert.ok(
    output.some((text) =>
      text.includes('edit:{"outcome":"selected","optionId":"reject-once"}'),
    ),
  );
  assert.ok(
    output.some((text) =>
      text.includes('cmd:{"outcome":"selected","optionId":"reject-once"}'),
    ),
  );

  // In apply mode: in-checkout edit auto-accepts (no prompt), shell command prompts once.
  output.length = 0;
  await antigravity.run({ ...turn, mode: 'apply' });
  assert.equal(approvalCalls, 1);
  assert.ok(
    output.some((text) =>
      text.includes('edit:{"outcome":"selected","optionId":"allow-once"}'),
    ),
  );
  assert.ok(
    output.some((text) =>
      text.includes('cmd:{"outcome":"selected","optionId":"allow-once"}'),
    ),
  );

  // Verify symlink escape and .git edits are blocked even in apply mode.
  await mkdir(path.join(cwd, '.git'), { recursive: true });
  await symlink(outside, path.join(cwd, 'escape-link'));
  for (const badPath of [
    '../outside.txt',
    'escape-link/new.txt',
    '.git/config',
  ]) {
    const { turn: badTurn } = await fixture(
      t,
      `
      globalThis.onReply = reply => {
        chunk('blocked:' + JSON.stringify(reply.result.outcome));
        finish();
      };
      send({
        id: 200,
        method: 'session/request_permission',
        params: {
          sessionId,
          toolCall: { toolCallId: 't2', title: 'Edit', kind: 'edit', locations: [{ path: ${JSON.stringify(badPath)} }] },
          options: [
            { optionId: 'allow-once', name: 'Allow once', kind: 'allow_once' },
            { optionId: 'reject-once', name: 'Reject once', kind: 'reject_once' }
          ]
        }
      });`,
    );
    await mkdir(path.join(badTurn.cwd, '.git'), { recursive: true });
    await symlink(outside, path.join(badTurn.cwd, 'escape-link'));
    let asked = 0;
    const msgs: string[] = [];
    badTurn.approve = async () => {
      asked++;
      return true;
    };
    badTurn.emit = (event) => msgs.push(event.text);
    await antigravity.run({ ...badTurn, mode: 'apply' });
    assert.equal(asked, 0, `should block ${badPath} without asking`);
    assert.ok(
      msgs.some((text) =>
        text.includes(
          'blocked:{"outcome":"selected","optionId":"reject-once"}',
        ),
      ),
    );
  }
});

test('non-end_turn stopReason and unexpected exit reject instead of succeeding', async (t) => {
  const { turn: refused } = await fixture(t, "finish('refusal');");
  await assert.rejects(antigravity.run(refused), /refused/i);

  const { turn: exited } = await fixture(
    t,
    "chunk('Partial'); process.exit(0);",
  );
  await assert.rejects(antigravity.run(exited), /exited/);
});

test(
  'cancellation sends session/cancel and terminates unresponsive Antigravity cleanly',
  { timeout: 10000 },
  async (t) => {
    const cancelledFile = path.join(tmpdir(), `sift-agy-cancel-${Date.now()}`);
    t.after(() => rm(cancelledFile, { force: true }));
    const { turn: cooperative } = await fixture(
      t,
      'setInterval(() => {}, 1000);',
      `globalThis.onCancel = () => { fs.writeFileSync(${JSON.stringify(cancelledFile)}, 'cancelled'); finish('cancelled'); };`,
    );
    const controller = new AbortController();
    const pending = antigravity.run({
      ...cooperative,
      signal: controller.signal,
    });
    const timer = setTimeout(() => controller.abort(), 150);
    try {
      await assert.rejects(pending, /cancelled|aborted|closed|exited/i);
    } finally {
      clearTimeout(timer);
    }
    assert.equal(await readFile(cancelledFile, 'utf8'), 'cancelled');

    const { turn: stuck } = await fixture(t, 'setInterval(() => {}, 1000);');
    const stuckController = new AbortController();
    const stuckPending = antigravity.run({
      ...stuck,
      signal: stuckController.signal,
    });
    const stuckTimer = setTimeout(() => stuckController.abort(), 100);
    try {
      await assert.rejects(stuckPending, /cancelled|aborted|closed|exited/i);
    } finally {
      clearTimeout(stuckTimer);
    }
  },
);

test('AgentRunner and providers() expose and run Antigravity ACP end-to-end', async (t) => {
  const root = await mkdtemp(path.join(tmpdir(), 'sift-agy-runner-'));
  const repo = await createSampleRepo(path.join(root, 'repo'));
  const binary = path.join(root, 'antigravity-acp');
  await writeFakeAntigravity(binary, `chunk('Antigravity ready.'); finish();`);
  const old = process.env.SIFT_ANTIGRAVITY_PATH;
  process.env.SIFT_ANTIGRAVITY_PATH = binary;
  t.after(async () => {
    if (old === undefined) {
      delete process.env.SIFT_ANTIGRAVITY_PATH;
    } else {
      process.env.SIFT_ANTIGRAVITY_PATH = old;
    }
    await rm(root, { recursive: true, force: true });
  });

  const list = await providers();
  const entry = list.find((p) => p.id === 'antigravity');
  assert.deepEqual(entry, {
    id: 'antigravity',
    label: 'Antigravity',
    transport: 'acp',
    installHint: 'Install the Antigravity CLI (agy) or antigravity-acp',
    available: true,
    capabilities: { resume: true, approvals: true, streaming: true },
  });

  const run = await new AgentRunner().start({
    review: { repo, base: 'main', head: 'HEAD' },
    provider: 'antigravity',
    mode: 'ask',
    question: 'Summarize this change',
  });
  await until(() => run.status !== 'running');
  assert.equal(run.status, 'completed');
  assert.ok(run.sessionId);
  assert.ok(
    run.events.some(
      (e) => e.kind === 'message' && e.text === 'Antigravity ready.',
    ),
  );
  assert.ok(
    run.events.some(
      (e) =>
        e.kind === 'activity' &&
        e.text.includes('Starting Antigravity conversation'),
    ),
  );
});
