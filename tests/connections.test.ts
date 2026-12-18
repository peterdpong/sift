import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, realpath, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import {
  CONNECTIONS,
  checkConnection,
  checkConnections,
  parseClaudeAuth,
  parseClaudeVersion,
  parseCodexAuth,
  parseCodexVersion,
  parseGhAuth,
  parseGhVersion,
} from '../core/connections';
import { HostService } from '../core/host';

test('gh version and both auth status formats are parsed', () => {
  assert.equal(
    parseGhVersion(
      'gh version 2.62.0 (2024-11-14)\nhttps://github.com/cli/cli/releases/tag/v2.62.0\n',
    ),
    '2.62.0',
  );
  assert.deepEqual(
    parseGhAuth({
      code: 0,
      stdout:
        'github.com\n  ✓ Logged in to github.com account octocat (keyring)\n',
      stderr: '',
    }),
    { signedIn: true, account: 'octocat' },
  );
  assert.deepEqual(
    parseGhAuth({
      code: 0,
      stdout: '',
      stderr:
        'github.com\n  ✓ Logged in to github.com as hubot (oauth_token)\n',
    }),
    { signedIn: true, account: 'hubot' },
  );
  assert.equal(
    parseGhAuth({
      code: 1,
      stdout: '',
      stderr: 'You are not logged into any GitHub hosts.',
    }).signedIn,
    false,
  );
});

test('claude version and JSON auth status formats are parsed', () => {
  assert.equal(parseClaudeVersion('2.1.348 (Claude Code)\n'), '2.1.348');
  assert.deepEqual(
    parseClaudeAuth({
      code: 0,
      stdout: JSON.stringify({
        loggedIn: true,
        authMethod: 'claude.ai',
        apiProvider: 'firstParty',
        email: 'octocat@example.com',
      }),
      stderr: '',
    }),
    { signedIn: true, account: 'octocat@example.com' },
  );
  assert.deepEqual(
    parseClaudeAuth({
      code: 0,
      stdout: JSON.stringify({
        loggedIn: true,
        authMethod: 'api_key',
        apiProvider: 'firstParty',
      }),
      stderr: '',
    }),
    { signedIn: true, detail: 'Signed in with API key' },
  );
  assert.deepEqual(
    parseClaudeAuth({
      code: 0,
      stdout: JSON.stringify({
        loggedIn: true,
        authMethod: 'oauth_token',
        apiProvider: 'firstParty',
      }),
      stderr: '',
    }),
    { signedIn: true, detail: 'Signed in with OAuth token' },
  );
  assert.deepEqual(
    parseClaudeAuth({
      code: 1,
      stdout: JSON.stringify({
        loggedIn: false,
        authMethod: 'none',
        apiProvider: 'firstParty',
      }),
      stderr: '',
    }),
    { signedIn: false, detail: 'Run claude auth login in a terminal.' },
  );
  assert.throws(
    () =>
      parseClaudeAuth({
        code: 1,
        stdout: '',
        stderr: "error: unknown command 'auth'",
      }),
    /unknown command/,
  );
});

test('codex version and login status formats are parsed', () => {
  assert.equal(parseCodexVersion('codex-cli 0.178.0\n'), '0.178.0');
  assert.deepEqual(
    parseCodexAuth({
      code: 0,
      stdout: 'Logged in using ChatGPT\n',
      stderr: '',
    }),
    { signedIn: true, detail: 'Signed in with ChatGPT' },
  );
  assert.deepEqual(
    parseCodexAuth({
      code: 0,
      stdout: '',
      stderr: 'Logged in using an API key - sk-proj-***\n',
    }),
    { signedIn: true, detail: 'Signed in with API key' },
  );
  assert.deepEqual(
    parseCodexAuth({
      code: 0,
      stdout: 'Logged in using workload identity\n',
      stderr: '',
    }),
    { signedIn: true, detail: 'Signed in with workload identity' },
  );
  assert.deepEqual(
    parseCodexAuth({
      code: 1,
      stdout: '',
      stderr: 'Not logged in\n',
    }),
    { signedIn: false, detail: 'Run codex login in a terminal.' },
  );
  assert.throws(
    () =>
      parseCodexAuth({
        code: 2,
        stdout: '',
        stderr: "error: unrecognized subcommand 'login'",
      }),
    /unrecognized subcommand/,
  );
});

function withEnv(
  t: test.TestContext,
  overrides: Record<string, string | undefined>,
) {
  const previous = new Map<string, string | undefined>();
  for (const [key, value] of Object.entries(overrides)) {
    previous.set(key, process.env[key]);
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  t.after(() => {
    for (const [key, value] of previous) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  });
}

async function fakeTools(
  t: test.TestContext,
  options: { gh: boolean; claude: boolean; codex: boolean },
) {
  const root = await realpath(await mkdtemp(path.join(tmpdir(), 'sift-conn-')));
  t.after(() => rm(root, { recursive: true, force: true }));
  const bin = path.join(root, 'bin');
  await mkdir(bin);

  const ghPath = path.join(bin, 'gh');
  await writeFile(
    ghPath,
    `#!${process.execPath}
const args = process.argv.slice(2);
if (args[0] === '--version') {
  process.stdout.write('gh version 9.9.9 (2026-01-01)\\n');
} else if (args[0] === 'auth') {
  if (${options.gh}) {
    process.stdout.write('github.com\\n  ✓ Logged in to github.com account octocat (keyring)\\n');
  } else {
    process.stderr.write('You are not logged into any GitHub hosts.\\n');
    process.exit(1);
  }
}
`,
    { mode: 0o755 },
  );

  const claudePath = path.join(bin, 'claude');
  await writeFile(
    claudePath,
    `#!${process.execPath}
const args = process.argv.slice(2);
if (args[0] === '--version') {
  process.stdout.write('2.1.348 (Claude Code)\\n');
} else if (args[0] === 'auth' && args[1] === 'status') {
  if (${options.claude}) {
    process.stdout.write(JSON.stringify({
      loggedIn: true,
      authMethod: 'claude.ai',
      apiProvider: 'firstParty',
      email: 'octocat@example.com',
    }) + '\\n');
  } else {
    process.stdout.write(JSON.stringify({
      loggedIn: false,
      authMethod: 'none',
      apiProvider: 'firstParty',
    }) + '\\n');
    process.exit(1);
  }
}
`,
    { mode: 0o755 },
  );

  const codexPath = path.join(bin, 'codex');
  await writeFile(
    codexPath,
    `#!${process.execPath}
const args = process.argv.slice(2);
if (args[0] === '--version') {
  process.stdout.write('codex-cli 0.178.0\\n');
} else if (args[0] === 'login' && args[1] === 'status') {
  if (${options.codex}) {
    process.stdout.write('Logged in using ChatGPT\\n');
  } else {
    process.stderr.write('Not logged in\\n');
    process.exit(1);
  }
}
`,
    { mode: 0o755 },
  );

  withEnv(t, {
    PATH: bin,
    SIFT_GH_PATH: ghPath,
    SIFT_CLAUDE_PATH: claudePath,
    SIFT_CODEX_PATH: codexPath,
  });

  return { gh: ghPath, claude: claudePath, codex: codexPath };
}

test('signed-in gh, claude, and codex are ready and report versions and accounts', async (t) => {
  const paths = await fakeTools(t, { gh: true, claude: true, codex: true });
  const statuses = await checkConnections();
  assert.deepEqual(statuses, [
    {
      id: 'gh',
      name: 'GitHub CLI',
      description: CONNECTIONS[0].description,
      state: 'ready',
      path: paths.gh,
      version: '9.9.9',
      account: 'octocat',
      detail: undefined,
    },
    {
      id: 'claude',
      name: 'Claude Code',
      description: CONNECTIONS[1].description,
      state: 'ready',
      path: paths.claude,
      version: '2.1.348',
      account: 'octocat@example.com',
      detail: undefined,
    },
    {
      id: 'codex',
      name: 'Codex',
      description: CONNECTIONS[2].description,
      state: 'ready',
      path: paths.codex,
      version: '0.178.0',
      account: undefined,
      detail: 'Signed in with ChatGPT',
    },
  ]);

  const host = new HostService();
  const hostStatuses = await host.call('connections');
  assert.deepEqual(
    hostStatuses.map((status) => [status.id, status.state]),
    [
      ['gh', 'ready'],
      ['claude', 'ready'],
      ['codex', 'ready'],
    ],
  );
});

test('signed-out tools report how to sign in', async (t) => {
  await fakeTools(t, { gh: false, claude: false, codex: false });
  const [gh, claude, codex] = await checkConnections();
  assert.equal(gh.state, 'signedOut');
  assert.equal(gh.version, '9.9.9');
  assert.match(gh.detail ?? '', /gh auth login/);

  assert.equal(claude.state, 'signedOut');
  assert.equal(claude.version, '2.1.348');
  assert.match(claude.detail ?? '', /claude auth login/);

  assert.equal(codex.state, 'signedOut');
  assert.equal(codex.version, '0.178.0');
  assert.match(codex.detail ?? '', /codex login/);
});

test('missing executables report how to install them', async (t) => {
  withEnv(t, {
    SIFT_GH_PATH: undefined,
    SIFT_CLAUDE_PATH: undefined,
    SIFT_CODEX_PATH: undefined,
  });

  const gh = await checkConnection({
    ...CONNECTIONS[0],
    binaries: ['sift-test-missing-gh'],
  });
  assert.equal(gh.state, 'missing');
  assert.equal(gh.path, undefined);
  assert.match(gh.detail ?? '', /brew install gh/);

  const claude = await checkConnection({
    ...CONNECTIONS[1],
    binaries: ['sift-test-missing-claude'],
  });
  assert.equal(claude.state, 'missing');
  assert.equal(claude.path, undefined);
  assert.match(claude.detail ?? '', /SIFT_CLAUDE_PATH/);

  const codex = await checkConnection({
    ...CONNECTIONS[2],
    binaries: ['sift-test-missing-codex'],
    extraSearchDirs: [],
  });
  assert.equal(codex.state, 'missing');
  assert.equal(codex.path, undefined);
  assert.match(codex.detail ?? '', /SIFT_CODEX_PATH/);
});

test('connection checks honor extraSearchDirs without SIFT_*_PATH overrides', async (t) => {
  const root = await realpath(
    await mkdtemp(path.join(tmpdir(), 'sift-extra-')),
  );
  t.after(() => rm(root, { recursive: true, force: true }));
  const extraDir = path.join(root, 'extra');
  await mkdir(extraDir);
  const binPath = path.join(extraDir, 'sift-test-codex');
  await writeFile(
    binPath,
    `#!${process.execPath}
const args = process.argv.slice(2);
if (args[0] === '--version') {
  process.stdout.write('codex-cli 0.178.0\\n');
} else if (args[0] === 'login' && args[1] === 'status') {
  process.stderr.write('Logged in using an API key - sk-proj-secret\\n');
}
`,
    { mode: 0o755 },
  );
  withEnv(t, { SIFT_CODEX_PATH: undefined });

  const status = await checkConnection({
    ...CONNECTIONS[2],
    binaries: ['sift-test-codex'],
    extraSearchDirs: [extraDir],
  });
  assert.equal(status.state, 'ready');
  assert.equal(status.path, binPath);
  assert.equal(status.version, '0.178.0');
  assert.equal(status.detail, 'Signed in with API key');
});
