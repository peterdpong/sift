import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, realpath, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import {
  deleteBranch,
  listLocalQueue,
  listPullRequestQueue,
  parsePorcelainStatus,
  resolveRef,
  runGitText,
  shortBranchName,
} from '../../core/git';
import { HostService } from '../../core/host';

test('localQueue summarizes working tree counts and local branch metadata', async (t) => {
  const root = await realpath(await mkdtemp(path.join(tmpdir(), 'rev-queue-')));
  t.after(() => rm(root, { recursive: true, force: true }));

  await runGitText(root, ['init', '-b', 'main']);
  await runGitText(root, ['config', 'user.name', 'Rev Test']);
  await runGitText(root, ['config', 'user.email', 'test@example.invalid']);

  await writeFile(path.join(root, 'base.txt'), 'base\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Initial commit']);
  const baseSha = await resolveRef(root, 'HEAD');

  await runGitText(root, ['switch', '-c', 'agent/feature']);
  await writeFile(path.join(root, 'feature.txt'), 'one\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Add feature file']);
  await writeFile(path.join(root, 'feature.txt'), 'two\n');
  await runGitText(root, ['commit', '-am', 'Refine feature file']);
  const featureSha = await resolveRef(root, 'HEAD');

  await runGitText(root, ['switch', 'main']);
  await writeFile(path.join(root, 'main-only.txt'), 'main\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Advance main']);
  const mainSha = await resolveRef(root, 'HEAD');

  await runGitText(root, ['switch', 'agent/feature']);

  // Create staged, unstaged, and untracked changes.
  await writeFile(path.join(root, 'staged.txt'), 'staged\n');
  await runGitText(root, ['add', 'staged.txt']);
  await writeFile(path.join(root, 'feature.txt'), 'unstaged edit\n');
  await writeFile(path.join(root, 'untracked.txt'), 'brand new\n');

  const queue = await listLocalQueue(root);
  assert.equal(queue.repo, root);
  assert.equal(queue.defaultBase, 'main');
  assert.deepEqual(queue.workingTree, {
    branch: 'agent/feature',
    sha: featureSha,
    changedFiles: 3,
    stagedFiles: 1,
    unstagedFiles: 1,
    untrackedFiles: 1,
    dirty: true,
  });

  const featureBranch = queue.branches.find((b) => b.name === 'agent/feature');
  const mainBranch = queue.branches.find((b) => b.name === 'main');
  assert.ok(featureBranch);
  assert.ok(mainBranch);

  assert.equal(featureBranch.ref, 'refs/heads/agent/feature');
  assert.equal(featureBranch.sha, featureSha);
  assert.equal(featureBranch.current, true);
  assert.equal(featureBranch.isDefault, false);
  assert.equal(featureBranch.ahead, 2);
  assert.equal(featureBranch.behind, 1);
  assert.equal(featureBranch.subject, 'Refine feature file');
  assert.equal(featureBranch.author, 'Rev Test');
  assert.ok(featureBranch.updatedAt.length > 0);

  assert.equal(mainBranch.sha, mainSha);
  assert.equal(mainBranch.current, false);
  assert.equal(mainBranch.isDefault, true);
  assert.equal(mainBranch.ahead, 0);
  assert.equal(mainBranch.behind, 0);
  assert.notEqual(mainSha, baseSha);

  // Clean checkout reports dirty: false and zero counts.
  await runGitText(root, ['reset', '--hard', 'HEAD']);
  await rm(path.join(root, 'untracked.txt'));
  const clean = await listLocalQueue(root);
  assert.equal(clean.workingTree.dirty, false);
  assert.equal(clean.workingTree.changedFiles, 0);
});

test('pullRequestQueue merges authored and review-requested PRs and handles gh errors', async (t) => {
  const root = await realpath(await mkdtemp(path.join(tmpdir(), 'rev-prq-')));
  t.after(() => rm(root, { recursive: true, force: true }));

  const repo = path.join(root, 'repo');
  const bin = path.join(root, 'bin');
  await mkdir(repo);
  await mkdir(bin);

  await runGitText(repo, ['init', '-b', 'main']);
  await runGitText(repo, ['config', 'user.name', 'Rev Test']);
  await runGitText(repo, ['config', 'user.email', 'test@example.invalid']);
  await runGitText(repo, ['commit', '--allow-empty', '-m', 'Initial']);

  const stateFile = path.join(root, 'gh-state.json');
  await writeFile(
    stateFile,
    JSON.stringify({
      mode: 'ok',
      authored: [
        {
          number: 10,
          title: 'My older agent PR',
          body: 'Old body',
          url: 'https://github.com/org/repo/pull/10',
          author: { login: 'me' },
          state: 'OPEN',
          isDraft: false,
          headRefName: 'agent/old',
          baseRefName: 'main',
          updatedAt: '2026-01-01T10:00:00Z',
          additions: 12,
          deletions: 3,
          changedFiles: 2,
          reviewDecision: 'REVIEW_REQUIRED',
        },
        {
          number: 12,
          title: 'My newer agent PR',
          body: 'New body',
          url: 'https://github.com/org/repo/pull/12',
          author: { login: 'me' },
          state: 'OPEN',
          isDraft: true,
          headRefName: 'agent/new',
          baseRefName: 'main',
          updatedAt: '2026-01-03T10:00:00Z',
          additions: 40,
          deletions: 5,
          changedFiles: 4,
          reviewDecision: '',
        },
      ],
      requested: [
        {
          number: 12,
          title: 'My newer agent PR',
          body: 'New body',
          url: 'https://github.com/org/repo/pull/12',
          author: { login: 'me' },
          state: 'OPEN',
          isDraft: true,
          headRefName: 'agent/new',
          baseRefName: 'main',
          updatedAt: '2026-01-03T10:00:00Z',
          additions: 40,
          deletions: 5,
          changedFiles: 4,
          reviewDecision: '',
        },
        {
          number: 15,
          title: 'Teammate review request',
          body: 'Please review',
          url: 'https://github.com/org/repo/pull/15',
          author: { login: 'teammate' },
          state: 'OPEN',
          isDraft: false,
          headRefName: 'fix/thing',
          baseRefName: 'main',
          updatedAt: '2026-01-05T10:00:00Z',
          additions: 8,
          deletions: 2,
          changedFiles: 1,
          reviewDecision: 'APPROVED',
        },
      ],
    }),
  );

  await writeFile(
    path.join(bin, 'gh'),
    `#!${process.execPath}
const fs = require('node:fs');
const state = JSON.parse(fs.readFileSync(${JSON.stringify(stateFile)}, 'utf8'));
if (state.mode === 'auth-error') {
  process.stderr.write('You are not logged into any GitHub hosts. Run gh auth login\\n');
  process.exit(1);
}
if (state.mode === 'no-remote') {
  process.stderr.write('none of the git remotes configured for this repository point to a known GitHub host\\n');
  process.exit(1);
}
const args = process.argv.slice(2);
if (args.includes('--author')) {
  process.stdout.write(JSON.stringify(state.authored));
} else if (args.includes('--search')) {
  process.stdout.write(JSON.stringify(state.requested));
} else {
  process.stdout.write('[]');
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

  const queue = await listPullRequestQueue(repo);
  assert.equal(queue.repo, repo);
  assert.equal(queue.unavailableReason, undefined);
  assert.deepEqual(
    queue.items.map((item) => [item.number, item.role]),
    [
      [12, 'both'],
      [10, 'authored'],
      [15, 'reviewRequested'],
    ],
  );
  assert.equal(queue.items[0].isDraft, true);
  assert.equal(queue.items[0].reviewDecision, undefined);
  assert.equal(queue.items[1].reviewDecision, 'REVIEW_REQUIRED');
  assert.equal(queue.items[2].author, 'teammate');
  assert.equal(queue.items[2].additions, 8);

  // Auth errors surface a helpful unavailableReason instead of throwing.
  await writeFile(stateFile, JSON.stringify({ mode: 'auth-error' }));
  const authError = await listPullRequestQueue(repo);
  assert.deepEqual(authError.items, []);
  assert.match(authError.unavailableReason || '', /gh auth login/);

  // Non-GitHub remotes surface a helpful unavailableReason.
  await writeFile(stateFile, JSON.stringify({ mode: 'no-remote' }));
  const noRemote = await listPullRequestQueue(repo);
  assert.deepEqual(noRemote.items, []);
  assert.match(noRemote.unavailableReason || '', /No GitHub remote/);

  const service = new HostService();
  t.after(() => service.close());
  await assert.rejects(
    service.call('localQueue', { repo: '' }),
    /Pass a repository folder/,
  );
  await assert.rejects(
    service.call('pullRequestQueue', { repo: '' }),
    /Pass a repository folder/,
  );
});

test('pullRequestQueue uses canonical repo URL from gh repo view for renamed repositories', async (t) => {
  const root = await realpath(
    await mkdtemp(path.join(tmpdir(), 'rev-prq-url-')),
  );
  t.after(() => rm(root, { recursive: true, force: true }));

  const repo = path.join(root, 'repo');
  const bin = path.join(root, 'bin');
  const callsFile = path.join(root, 'calls.jsonl');
  await mkdir(repo);
  await mkdir(bin);

  await runGitText(repo, ['init', '-b', 'main']);
  await runGitText(repo, ['config', 'user.name', 'Rev Test']);
  await runGitText(repo, ['config', 'user.email', 'test@example.invalid']);
  await runGitText(repo, ['commit', '--allow-empty', '-m', 'Initial']);

  await writeFile(
    path.join(bin, 'gh'),
    `#!${process.execPath}
const fs = require('node:fs');
const args = process.argv.slice(2);
fs.appendFileSync(${JSON.stringify(callsFile)}, JSON.stringify(args) + '\\n');
if (args[0] === 'repo' && args[1] === 'view') {
  process.stdout.write(JSON.stringify({ url: 'https://github.com/org/canonical-repo' }));
  process.exit(0);
}
if (args.includes('--author') && args.includes('https://github.com/org/canonical-repo')) {
  process.stdout.write(JSON.stringify([{
    number: 60,
    title: 'Renamed repo PR',
    body: '',
    url: 'https://github.com/org/canonical-repo/pull/60',
    author: { login: 'me' },
    state: 'OPEN',
    isDraft: true,
    headRefName: 'feature',
    baseRefName: 'main',
    updatedAt: '2026-01-05T10:00:00Z',
    additions: 5,
    deletions: 1,
    changedFiles: 1,
    reviewDecision: '',
  }]));
  process.exit(0);
}
process.stdout.write('[]');
`,
    { mode: 0o755 },
  );

  const previousPath = process.env.PATH;
  process.env.PATH = `${bin}${path.delimiter}${previousPath || ''}`;
  t.after(() => {
    if (previousPath === undefined) delete process.env.PATH;
    else process.env.PATH = previousPath;
  });

  const queue = await listPullRequestQueue(repo);
  assert.equal(queue.items.length, 1);
  assert.equal(queue.items[0].number, 60);
  assert.equal(queue.items[0].role, 'authored');
});

test('pullRequestQueue includes opened merged PRs by number and updates cached metadata', async (t) => {
  const root = await realpath(
    await mkdtemp(path.join(tmpdir(), 'rev-prq-merged-')),
  );
  t.after(() => rm(root, { recursive: true, force: true }));

  const repo = path.join(root, 'repo');
  const bin = path.join(root, 'bin');
  const callsFile = path.join(root, 'calls.jsonl');
  await mkdir(repo);
  await mkdir(bin);

  await runGitText(repo, ['init', '-b', 'main']);
  await runGitText(repo, ['config', 'user.name', 'Rev Test']);
  await runGitText(repo, ['config', 'user.email', 'test@example.invalid']);
  await runGitText(repo, ['commit', '--allow-empty', '-m', 'Initial']);

  const { createHash } = await import('node:crypto');
  const headRef = 'refs/sift/org/repo/42/head';
  const cacheDir = path.join(repo, '.git', 'sift');
  const cacheFile = path.join(
    cacheDir,
    `pr-${createHash('sha256').update(headRef).digest('hex').slice(0, 24)}.json`,
  );
  await mkdir(cacheDir, { recursive: true });
  await writeFile(
    cacheFile,
    JSON.stringify({
      number: 42,
      title: 'Old title',
      body: '',
      url: 'https://github.com/org/repo/pull/42',
      author: 'me',
      state: 'OPEN',
      isDraft: false,
      headRefName: 'feat/merged',
      baseRefName: 'main',
      comparisonBaseRefName: 'stack-parent',
      updatedAt: '2026-01-01T00:00:00Z',
    }),
  );

  await writeFile(
    path.join(bin, 'gh'),
    `#!${process.execPath}
const fs = require('node:fs');
const args = process.argv.slice(2);
fs.appendFileSync(${JSON.stringify(callsFile)}, JSON.stringify(args) + '\\n');
if (args[0] === 'repo' && args[1] === 'view') {
  process.stdout.write(JSON.stringify({ url: 'https://github.com/org/repo' }));
  process.exit(0);
}
if (args[0] === 'pr' && args[1] === 'list' && args.includes('--author')) {
  process.stdout.write(JSON.stringify([{
    number: 10,
    title: 'Still open PR',
    body: '',
    url: 'https://github.com/org/repo/pull/10',
    author: { login: 'me' },
    state: 'OPEN',
    isDraft: false,
    headRefName: 'feat/open',
    baseRefName: 'main',
    updatedAt: '2026-01-05T10:00:00Z',
    additions: 5,
    deletions: 1,
    changedFiles: 1,
    reviewDecision: '',
  }]));
  process.exit(0);
}
if (args[0] === 'pr' && args[1] === 'view' && args[2] === '42') {
  process.stdout.write(JSON.stringify({
    number: 42,
    title: 'Merged PR',
    body: 'Done!',
    url: 'https://github.com/org/repo/pull/42',
    author: { login: 'me' },
    state: 'MERGED',
    isDraft: false,
    headRefName: 'feat/merged',
    baseRefName: 'main',
    updatedAt: '2026-01-06T10:00:00Z',
    additions: 20,
    deletions: 3,
    changedFiles: 2,
    reviewDecision: 'APPROVED',
  }));
  process.exit(0);
}
process.stdout.write('[]');
`,
    { mode: 0o755 },
  );

  const previousPath = process.env.PATH;
  process.env.PATH = `${bin}${path.delimiter}${previousPath || ''}`;
  t.after(() => {
    if (previousPath === undefined) delete process.env.PATH;
    else process.env.PATH = previousPath;
  });

  const service = new HostService();
  t.after(() => service.close());
  const queue = await service.call('pullRequestQueue', {
    repo,
    includeNumbers: [10, 42, 42],
  });

  assert.deepEqual(
    queue.items.map((item) => [item.number, item.state, item.role]),
    [
      [10, 'OPEN', 'authored'],
      [42, 'MERGED', 'opened'],
    ],
  );

  // Only the missing PR (#42) should trigger `gh pr view`; #10 was already open.
  const { readFile } = await import('node:fs/promises');
  const calls = (await readFile(callsFile, 'utf8'))
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line));
  const viewCalls = calls.filter(
    (args) => args[0] === 'pr' && args[1] === 'view',
  );
  assert.equal(viewCalls.length, 1);
  assert.equal(viewCalls[0][2], '42');

  // Cached PR metadata is updated to MERGED while keeping comparisonBaseRefName.
  const cached = JSON.parse(await readFile(cacheFile, 'utf8'));
  assert.equal(cached.state, 'MERGED');
  assert.equal(cached.title, 'Merged PR');
  assert.equal(cached.comparisonBaseRefName, 'stack-parent');
});

test('shortBranchName normalizes local and remote refs while ignoring non-branch refs', () => {
  assert.equal(shortBranchName('refs/heads/main', []), 'main');
  assert.equal(shortBranchName('refs/heads/agent/fix', []), 'agent/fix');
  assert.equal(shortBranchName('refs/remotes/origin/main', ['origin']), 'main');
  assert.equal(
    shortBranchName('refs/remotes/origin/team/main', ['origin', 'origin/team']),
    'main',
  );
  assert.equal(
    shortBranchName('origin/team/release', ['origin', 'origin/team']),
    'release',
  );
  assert.equal(shortBranchName('main', ['origin']), 'main');
  assert.equal(shortBranchName('refs/remotes/unknown/main', ['origin']), null);
  assert.equal(shortBranchName('refs/tags/v1.0.0', ['origin']), null);
  assert.equal(shortBranchName('HEAD', ['origin']), null);
  assert.equal(shortBranchName('HEAD~1', ['origin']), null);
  assert.equal(shortBranchName('', ['origin']), null);
});

test('parsePorcelainStatus extracts staged/unstaged flags and skips rename/copy source paths', () => {
  const output = [
    'M  staged.ts',
    ' M unstaged.ts',
    'MM both.ts',
    'R  new-name.ts',
    'old-name.ts',
    'C  copied.ts',
    'original.ts',
    '?? untracked.ts',
    '',
  ].join('\0');

  assert.deepEqual(parsePorcelainStatus(output), [
    { path: 'staged.ts', staged: true, unstaged: false },
    { path: 'unstaged.ts', staged: false, unstaged: true },
    { path: 'both.ts', staged: true, unstaged: true },
    { path: 'new-name.ts', staged: true, unstaged: false },
    { path: 'copied.ts', staged: true, unstaged: false },
    { path: 'untracked.ts', staged: false, unstaged: false },
  ]);
});

test('localQueue resolves stack parents and computes counts relative to the parent branch', async (t) => {
  const root = await realpath(
    await mkdtemp(path.join(tmpdir(), 'rev-queue-stack-')),
  );
  t.after(() => rm(root, { recursive: true, force: true }));

  await runGitText(root, ['init', '-b', 'main']);
  await runGitText(root, ['config', 'user.name', 'Rev Test']);
  await runGitText(root, ['config', 'user.email', 'test@example.invalid']);

  await writeFile(path.join(root, 'base.txt'), 'base\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Initial commit']);

  await runGitText(root, ['switch', '-c', 'parent']);
  await writeFile(path.join(root, 'parent.txt'), 'one\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Parent commit 1']);
  await writeFile(path.join(root, 'parent.txt'), 'two\n');
  await runGitText(root, ['commit', '-am', 'Parent commit 2']);

  await runGitText(root, ['switch', '-c', 'child']);
  await writeFile(path.join(root, 'child.txt'), 'child\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Child commit']);

  await runGitText(root, ['switch', 'main']);
  await writeFile(path.join(root, 'main.txt'), 'main\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Advance main']);

  const queue = await listLocalQueue(root);
  const mainBranch = queue.branches.find((b) => b.name === 'main');
  const parentBranch = queue.branches.find((b) => b.name === 'parent');
  const childBranch = queue.branches.find((b) => b.name === 'child');

  assert.ok(mainBranch && parentBranch && childBranch);

  assert.equal(mainBranch.base, undefined);
  assert.equal(mainBranch.ahead, 0);
  assert.equal(mainBranch.behind, 0);

  assert.equal(parentBranch.base, undefined);
  assert.equal(parentBranch.ahead, 2);
  assert.equal(parentBranch.behind, 1);

  assert.equal(childBranch.base, 'parent');
  assert.equal(childBranch.ahead, 1);
  assert.equal(childBranch.behind, 0);
});

test('deleteBranch deletes merged branches, reports unmerged branches, and refuses current branch', async (t) => {
  const root = await realpath(
    await mkdtemp(path.join(tmpdir(), 'rev-delete-branch-')),
  );
  t.after(() => rm(root, { recursive: true, force: true }));

  await runGitText(root, ['init', '-b', 'main']);
  await runGitText(root, ['config', 'user.name', 'Rev Test']);
  await runGitText(root, ['config', 'user.email', 'test@example.invalid']);

  await writeFile(path.join(root, 'base.txt'), 'base\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Initial commit']);

  // Create a merged branch (same commit as main) and an unmerged branch.
  await runGitText(root, ['branch', 'merged-branch']);
  await runGitText(root, ['switch', '-c', 'unmerged-branch']);
  await writeFile(path.join(root, 'feature.txt'), 'feature\n');
  await runGitText(root, ['add', '.']);
  await runGitText(root, ['commit', '-m', 'Unmerged commit']);
  await runGitText(root, ['switch', 'main']);

  // Deleting the currently checked-out branch is refused.
  await assert.rejects(
    deleteBranch(root, 'main'),
    /currently checked-out branch/,
  );

  // Deleting a missing branch is refused.
  await assert.rejects(deleteBranch(root, 'does-not-exist'), /does not exist/);

  // Deleting a merged branch succeeds via HostService without force.
  const host = new HostService();
  t.after(() => host.close());
  assert.deepEqual(
    await host.call('deleteBranch', {
      repo: root,
      branch: 'refs/heads/merged-branch',
    }),
    { deleted: true },
  );

  // Deleting an unmerged branch without force reports unmerged: true and preserves the branch.
  assert.deepEqual(
    await host.call('deleteBranch', { repo: root, branch: 'unmerged-branch' }),
    { deleted: false, unmerged: true },
  );
  const stillThere = await listLocalQueue(root);
  assert.ok(stillThere.branches.some((b) => b.name === 'unmerged-branch'));

  // Force-deleting removes the unmerged branch.
  assert.deepEqual(
    await host.call('deleteBranch', {
      repo: root,
      branch: 'unmerged-branch',
      force: true,
    }),
    { deleted: true },
  );
  const afterDelete = await listLocalQueue(root);
  assert.ok(!afterDelete.branches.some((b) => b.name === 'unmerged-branch'));
});
