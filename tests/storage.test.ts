import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  mkdir,
  mkdtemp,
  readdir,
  rm,
  utimes,
  writeFile,
} from 'node:fs/promises';
import path from 'node:path';
import { tmpdir } from 'node:os';
import { filePatch, hash, inspect, runGitText as git } from '../core/git';
import { HostService } from '../core/host';
import { readReviewState, updateReviewState } from '../core/review-state';
import {
  clearRepoStorage,
  DEFAULT_STALE_AFTER_MS,
  inspectReposStorage,
  inspectRepoStorage,
  pruneRepoStorage,
} from '../core/storage';

async function fixture(t: any) {
  const repo = await mkdtemp(path.join(tmpdir(), 'sift-storage-'));
  t.after(() => rm(repo, { recursive: true, force: true }));

  await git(repo, ['init', '-b', 'main']);
  await git(repo, ['config', 'user.name', 'Storage Test']);
  await git(repo, ['config', 'user.email', 'storage@example.invalid']);

  await writeFile(path.join(repo, 'app.ts'), 'export const value = 1;\n');
  await git(repo, ['add', '.']);
  await git(repo, ['commit', '-m', 'base']);

  await git(repo, ['switch', '-c', 'feature']);
  await writeFile(path.join(repo, 'app.ts'), 'export const value = 2;\n');
  await git(repo, ['commit', '-am', 'feature change']);

  const gitDir = (await git(repo, ['rev-parse', '--absolute-git-dir'])).trim();
  return { repo, storageDir: path.join(gitDir, 'sift') };
}

test('inspectRepoStorage summarizes stored metadata without creating .git/sift', async (t) => {
  const { repo, storageDir } = await fixture(t);

  const empty = await inspectRepoStorage(repo);
  assert.equal(empty.repo, repo);
  assert.equal(empty.storageDir, storageDir);
  assert.equal(empty.totalBytes, 0);
  assert.equal(empty.reviewCount, 0);
  assert.equal(empty.staleCount, 0);
  assert.equal(empty.error, undefined);
  await assert.rejects(readdir(storageDir), { code: 'ENOENT' });

  const review = await inspect({ repo, base: 'main', head: 'feature' });
  const patch = await filePatch(review, 'app.ts');
  await updateReviewState(review, (state) => {
    state.viewed['app.ts'] = patch.digest;
  });

  // Also seed a review file with comments/threads (agent-thread-history shape)
  // and a corrupt backup file to verify full breakdown reporting.
  await writeFile(
    path.join(storageDir, 'with-threads.json'),
    JSON.stringify({
      viewed: { 'a.ts': 'd1', 'b.ts': 'd2' },
      comments: [{ id: 'c1' }, { id: 'c2' }],
      threads: [{ id: 't1', turns: [] }],
      meta: {
        head: 'feature',
        base: 'main',
        mode: 'branch',
        updatedAt: new Date().toISOString(),
      },
    }),
  );
  await writeFile(path.join(storageDir, 'dead.json.corrupt-123'), '{ broken');

  const summary = await inspectRepoStorage(repo);
  assert.equal(summary.reviewCount, 2);
  assert.equal(summary.viewedFiles, 3);
  assert.equal(summary.commentCount, 2);
  assert.equal(summary.threadCount, 1);
  assert.equal(summary.corruptCount, 1);
  assert.equal(summary.staleCount, 1);
  assert.ok(summary.totalBytes > 0);
  assert.ok(summary.staleBytes > 0);
});

test('pruneRepoStorage removes state for deleted branches and keeps active branches', async (t) => {
  const { repo, storageDir } = await fixture(t);

  // Create a second branch that stays alive.
  await git(repo, ['switch', '-c', 'keep-me', 'main']);
  await writeFile(path.join(repo, 'keep.ts'), 'export const keep = true;\n');
  await git(repo, ['add', '.']);
  await git(repo, ['commit', '-m', 'keep']);

  const doomedReview = await inspect({ repo, base: 'main', head: 'feature' });
  const doomedPatch = await filePatch(doomedReview, 'app.ts');
  await updateReviewState(doomedReview, (state) => {
    state.viewed['app.ts'] = doomedPatch.digest;
  });

  const activeReview = await inspect({ repo, base: 'main', head: 'keep-me' });
  const activePatch = await filePatch(activeReview, 'keep.ts');
  await updateReviewState(activeReview, (state) => {
    state.viewed['keep.ts'] = activePatch.digest;
  });

  // Delete `feature`; `keep-me` still exists.
  await git(repo, ['branch', '-D', 'feature']);

  const before = await inspectRepoStorage(repo);
  assert.equal(before.reviewCount, 2);
  assert.equal(before.staleCount, 1);

  const pruned = await pruneRepoStorage(repo);
  assert.equal(pruned.removedFiles, 1);
  assert.ok(pruned.removedBytes > 0);

  const remaining = await readdir(storageDir);
  assert.deepEqual(remaining, [`${activeReview.scopeKey}.json`]);

  const activeState = await readReviewState(activeReview);
  assert.equal(activeState.viewed['keep.ts'], activePatch.digest);
});

test('pruneRepoStorage removes closed/merged PR caches, their review state, and refs/sift refs', async (t) => {
  const { repo, storageDir } = await fixture(t);
  await mkdir(storageDir, { recursive: true });

  const headSha = (await git(repo, ['rev-parse', 'feature'])).trim();
  const baseSha = (await git(repo, ['rev-parse', 'main'])).trim();

  const mergedHeadRef = 'refs/sift/acme/widget/42/head';
  const mergedBaseRef = 'refs/sift/acme/widget/42/base';
  await git(repo, ['update-ref', mergedHeadRef, headSha]);
  await git(repo, ['update-ref', mergedBaseRef, baseSha]);

  const openHeadRef = 'refs/sift/acme/widget/43/head';
  const openBaseRef = 'refs/sift/acme/widget/43/base';
  await git(repo, ['update-ref', openHeadRef, headSha]);
  await git(repo, ['update-ref', openBaseRef, baseSha]);

  await writeFile(
    path.join(storageDir, `pr-${hash(mergedHeadRef).slice(0, 24)}.json`),
    JSON.stringify({
      number: 42,
      state: 'MERGED',
      url: 'https://github.com/acme/widget/pull/42',
      headRefName: 'feature',
      baseRefName: 'main',
    }),
  );
  await writeFile(
    path.join(storageDir, `pr-${hash(openHeadRef).slice(0, 24)}.json`),
    JSON.stringify({
      number: 43,
      state: 'OPEN',
      url: 'https://github.com/acme/widget/pull/43',
      headRefName: 'other',
      baseRefName: 'main',
    }),
  );
  await writeFile(
    path.join(storageDir, 'merged-pr-state.json'),
    JSON.stringify({
      viewed: { 'app.ts': 'd1' },
      meta: {
        head: mergedHeadRef,
        base: mergedBaseRef,
        mode: 'branch',
        updatedAt: new Date().toISOString(),
        prUrl: 'https://github.com/acme/widget/pull/42',
      },
    }),
  );
  await writeFile(
    path.join(storageDir, 'open-pr-state.json'),
    JSON.stringify({
      viewed: { 'app.ts': 'd1' },
      meta: {
        head: openHeadRef,
        base: openBaseRef,
        mode: 'branch',
        updatedAt: new Date().toISOString(),
        prUrl: 'https://github.com/acme/widget/pull/43',
      },
    }),
  );

  const before = await inspectRepoStorage(repo);
  assert.equal(before.prCacheCount, 2);
  assert.equal(before.reviewCount, 2);
  assert.equal(before.staleCount, 2);

  const pruned = await pruneRepoStorage(repo);
  assert.equal(pruned.removedFiles, 2);
  assert.equal(pruned.removedRefs, 2);

  const refsAfter = await git(repo, [
    'for-each-ref',
    '--format=%(refname)',
    'refs/sift',
  ]);
  assert.equal(refsAfter.includes(mergedHeadRef), false);
  assert.equal(refsAfter.includes(mergedBaseRef), false);
  assert.equal(refsAfter.includes(openHeadRef), true);
  assert.equal(refsAfter.includes(openBaseRef), true);

  const after = await inspectRepoStorage(repo);
  assert.equal(after.prCacheCount, 1);
  assert.equal(after.reviewCount, 1);
  assert.equal(after.staleCount, 0);
});

test('pruneRepoStorage removes empty state files and expired legacy files while keeping fresh legacy files', async (t) => {
  const { repo, storageDir } = await fixture(t);
  await mkdir(storageDir, { recursive: true });

  const now = Date.now();
  const emptyFile = path.join(storageDir, 'empty.json');
  const freshLegacy = path.join(storageDir, 'fresh-legacy.json');
  const oldLegacy = path.join(storageDir, 'old-legacy.json');

  await writeFile(emptyFile, JSON.stringify({ viewed: {} }));
  await writeFile(freshLegacy, JSON.stringify({ viewed: { 'app.ts': 'abc' } }));
  await writeFile(oldLegacy, JSON.stringify({ viewed: { 'app.ts': 'old' } }));

  const expired = new Date(now - DEFAULT_STALE_AFTER_MS - 60_000);
  await utimes(oldLegacy, expired, expired);

  const pruned = await pruneRepoStorage(repo, { now });
  assert.equal(pruned.removedFiles, 2);

  const remaining = await readdir(storageDir);
  assert.deepEqual(remaining, ['fresh-legacy.json']);
});

test('clearRepoStorage wipes all metadata for one repo without touching other repos', async (t) => {
  const first = await fixture(t);
  const second = await fixture(t);

  for (const { repo } of [first, second]) {
    const review = await inspect({ repo, base: 'main', head: 'feature' });
    const patch = await filePatch(review, 'app.ts');
    await updateReviewState(review, (state) => {
      state.viewed['app.ts'] = patch.digest;
    });
  }

  const host = new HostService();
  t.after(() => host.close());

  const initial = await host.call('storage', {
    repos: [first.repo, second.repo],
  });
  assert.equal(initial.length, 2);
  assert.equal(initial[0].reviewCount, 1);
  assert.equal(initial[1].reviewCount, 1);

  const cleared = await host.call('clearStorage', { repo: first.repo });
  assert.equal(cleared.cleared.removedFiles, 1);
  assert.equal(cleared.summary.reviewCount, 0);
  assert.equal(cleared.summary.totalBytes, 0);

  const after = await inspectReposStorage([first.repo, second.repo]);
  assert.equal(after[0].reviewCount, 0);
  assert.equal(after[1].reviewCount, 1);

  const clearedSecond = await clearRepoStorage(second.repo);
  assert.equal(clearedSecond.removedFiles, 1);
});

test('inspectReposStorage tolerates missing folders gracefully', async (t) => {
  const { repo } = await fixture(t);
  const missing = path.join(repo, 'does-not-exist');
  const results = await inspectReposStorage([repo, missing]);
  assert.equal(results.length, 2);
  assert.equal(results[0].error, undefined);
  assert.ok(results[1].error);
});
