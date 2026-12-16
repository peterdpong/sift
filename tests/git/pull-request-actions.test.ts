import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  mkdir,
  mkdtemp,
  readFile,
  realpath,
  rm,
  writeFile,
} from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import {
  assertBranchName,
  deletePullRequestBranch,
  mergeMethods,
  pullRequestActionArgs,
  pullRequestBranchStatus,
  runGitText,
  runPullRequestAction,
} from '../../core/git';
import { HostService } from '../../core/host';

const URL = 'https://github.com/rev-test/widget/pull/42';

test('pull request actions map to gh commands for the PR URL', () => {
  assert.deepEqual(pullRequestActionArgs(URL, { type: 'ready' }), [
    'pr',
    'ready',
    URL,
  ]);
  assert.deepEqual(pullRequestActionArgs(URL, { type: 'draft' }), [
    'pr',
    'ready',
    '--undo',
    URL,
  ]);
  for (const method of ['squash', 'merge', 'rebase'] as const) {
    assert.deepEqual(pullRequestActionArgs(URL, { type: 'merge', method }), [
      'pr',
      'merge',
      `--${method}`,
      URL,
    ]);
  }
  assert.throws(
    () =>
      pullRequestActionArgs(URL, {
        type: 'merge',
        method: 'admin' as 'squash',
      }),
    /Unknown merge method/,
  );
  assert.throws(
    () => pullRequestActionArgs(URL, { type: 'close' } as never),
    /Unknown pull request action/,
  );
  assert.throws(
    () => pullRequestActionArgs('--admin', { type: 'ready' }),
    /github\.com pull request URL/,
  );
});

test('merge methods and actions run gh in the repository', async (t) => {
  const root = await realpath(
    await mkdtemp(path.join(tmpdir(), 'rev-pr-actions-')),
  );
  t.after(() => rm(root, { recursive: true, force: true }));
  const repo = path.join(root, 'repo');
  await mkdir(repo);
  await runGitText(repo, ['init', '-b', 'main']);

  const bin = path.join(root, 'bin');
  const log = path.join(root, 'gh.log');
  await mkdir(bin);
  const details = {
    number: 42,
    title: 'Update file',
    body: '',
    url: URL,
    author: { login: 'reviewer' },
    state: 'OPEN',
    isDraft: false,
    headRefName: 'feature',
    baseRefName: 'main',
    updatedAt: '2026-01-01T00:00:00Z',
  };
  await writeFile(
    path.join(bin, 'gh'),
    `#!${process.execPath}
const fs = require('node:fs');
const args = process.argv.slice(2);
fs.appendFileSync(${JSON.stringify(log)}, JSON.stringify(args) + '\\n');
if (args[0] === 'repo') {
  process.stdout.write(JSON.stringify({ squashMergeAllowed: true, mergeCommitAllowed: false, rebaseMergeAllowed: true }));
} else if (args[1] === 'view') {
  process.stdout.write(${JSON.stringify(JSON.stringify(details))});
}
`,
    { mode: 0o755 },
  );
  const previousPath = process.env.PATH;
  process.env.PATH = `${bin}${path.delimiter}${previousPath || ''}`;
  t.after(() => {
    if (previousPath === undefined) delete process.env.PATH;
    else process.env.PATH = previousPath;
  });

  assert.deepEqual(await mergeMethods(repo, URL), ['squash', 'rebase']);

  const pr = await runPullRequestAction(repo, URL, {
    type: 'merge',
    method: 'squash',
  });
  assert.equal(pr.author, 'reviewer');
  assert.equal(pr.number, 42);

  const host = new HostService();
  await host.call('pullRequestAction', {
    repo,
    url: URL,
    action: { type: 'draft' },
  });

  const calls = (await readFile(log, 'utf8'))
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line));
  assert.deepEqual(calls, [
    [
      'repo',
      'view',
      'rev-test/widget',
      '--json',
      'squashMergeAllowed,mergeCommitAllowed,rebaseMergeAllowed',
    ],
    ['pr', 'merge', '--squash', URL],
    [
      'pr',
      'view',
      URL,
      '--json',
      'number,title,body,author,state,isDraft,headRefName,baseRefName,updatedAt,url',
    ],
    ['pr', 'ready', '--undo', URL],
    [
      'pr',
      'view',
      URL,
      '--json',
      'number,title,body,author,state,isDraft,headRefName,baseRefName,updatedAt,url',
    ],
  ]);
});

test('branch status and deletion handle local, checked-out, and remote branches', async (t) => {
  assert.equal(assertBranchName('feat/pr-controls'), 'feat/pr-controls');
  for (const invalid of [
    '',
    'HEAD',
    '--delete',
    '../escape',
    'a..b',
    'bad name',
    'branch.lock',
  ]) {
    assert.throws(() => assertBranchName(invalid), /Invalid branch name/);
  }

  const root = await realpath(
    await mkdtemp(path.join(tmpdir(), 'sift-pr-branch-')),
  );
  t.after(() => rm(root, { recursive: true, force: true }));
  const repo = path.join(root, 'repo');
  await mkdir(repo);
  await runGitText(repo, ['init', '-b', 'main']);
  await runGitText(repo, ['config', 'user.email', 'test@example.com']);
  await runGitText(repo, ['config', 'user.name', 'Test']);
  await writeFile(path.join(repo, 'a.txt'), 'base\n');
  await runGitText(repo, ['add', 'a.txt']);
  await runGitText(repo, ['commit', '-m', 'init']);
  await runGitText(repo, [
    'remote',
    'add',
    'origin',
    'https://github.com/rev-test/widget.git',
  ]);

  // Create a feature branch with an unmerged commit (like after a squash merge).
  await runGitText(repo, ['checkout', '-b', 'feat/ship-it']);
  await writeFile(path.join(repo, 'a.txt'), 'feature\n');
  await runGitText(repo, ['commit', '-am', 'feature']);
  const headSha = (await runGitText(repo, ['rev-parse', 'HEAD'])).trim();
  await runGitText(repo, [
    'update-ref',
    'refs/remotes/origin/feat/ship-it',
    headSha,
  ]);

  const bin = path.join(root, 'bin');
  const remoteState = path.join(root, 'remote-exists');
  await mkdir(bin);
  await writeFile(remoteState, '1');
  await writeFile(
    path.join(bin, 'gh'),
    `#!${process.execPath}
const fs = require('node:fs');
const args = process.argv.slice(2);
if (args[0] === 'api' && args[1] === '-X' && args[2] === 'DELETE') {
  if (args[3] !== 'repos/rev-test/widget/git/refs/heads/feat/ship-it') {
    process.stderr.write('unexpected path: ' + args[3]);
    process.exit(1);
  }
  fs.rmSync(${JSON.stringify(remoteState)}, { force: true });
  process.exit(0);
}
if (args[0] === 'api' && args[1] === 'repos/rev-test/widget/git/ref/heads/feat/ship-it') {
  if (fs.existsSync(${JSON.stringify(remoteState)})) {
    process.stdout.write('{}');
    process.exit(0);
  }
  process.stderr.write('gh: Not Found (HTTP 404)');
  process.exit(1);
}
process.stderr.write('unexpected args: ' + JSON.stringify(args));
process.exit(1);
`,
    { mode: 0o755 },
  );
  const previousPath = process.env.PATH;
  process.env.PATH = `${bin}${path.delimiter}${previousPath || ''}`;
  t.after(() => {
    if (previousPath === undefined) delete process.env.PATH;
    else process.env.PATH = previousPath;
  });

  // While checked out on the branch, localCheckedOut is true.
  const host = new HostService();
  assert.deepEqual(
    await host.call('pullRequestBranchStatus', {
      repo,
      url: URL,
      branch: 'feat/ship-it',
    }),
    { local: true, localCheckedOut: true, remote: true },
  );

  // Switch back to main so local deletion is allowed.
  await runGitText(repo, ['checkout', 'main']);
  assert.deepEqual(await pullRequestBranchStatus(repo, URL, 'feat/ship-it'), {
    local: true,
    localCheckedOut: false,
    remote: true,
  });

  // Delete both remote and local in one call and verify remote-tracking ref is pruned.
  const after = await host.call('deletePullRequestBranch', {
    repo,
    url: URL,
    branch: 'feat/ship-it',
    target: 'both',
  });
  assert.deepEqual(after, {
    local: false,
    localCheckedOut: false,
    remote: false,
  });
  await assert.rejects(() =>
    runGitText(repo, [
      'show-ref',
      '--verify',
      '--quiet',
      'refs/remotes/origin/feat/ship-it',
    ]),
  );

  await assert.rejects(
    () => deletePullRequestBranch(repo, URL, 'feat/ship-it', 'invalid' as never),
    /Unknown branch delete target/,
  );
});
