import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import path from 'node:path';
import { tmpdir } from 'node:os';
import { runGitText as git, inspect } from '../core/git';
import { readReviewState, addComment } from '../core/review-state';
import { preparePrompt } from '../core/agents/prompt';
import type { ReviewRequest } from '../core/types';

async function fixture(t: any) {
  const repo = await mkdtemp(path.join(tmpdir(), 'sift-test-'));
  t.after(() => rm(repo, { recursive: true, force: true }));
  await git(repo, ['init', '-b', 'main']);
  await git(repo, ['config', 'user.name', 'Test']);
  await git(repo, ['config', 'user.email', 'test@example.invalid']);
  await writeFile(path.join(repo, 'app.ts'), 'export const answer = 1;\n');
  await git(repo, ['add', '.']);
  await git(repo, ['commit', '-m', 'base']);
  await git(repo, ['switch', '-c', 'feature']);
  await writeFile(path.join(repo, 'app.ts'), 'export const answer = 2;\n');
  await git(repo, ['commit', '-am', 'change']);
  return { repo, base: 'main', head: 'HEAD' } satisfies ReviewRequest;
}

const selection = {
  scope: 'lines' as const,
  path: 'app.ts',
  side: 'additions' as const,
  start: 1,
  end: 1,
};

test('feedback persists, concurrent mutations do not lose comments, and stale feedback is rejected', async (t) => {
  const r = await fixture(t);
  const review = await inspect(r);
  await Promise.all(
    Array.from({ length: 6 }, (_, i) =>
      addComment(review, selection, `Request ${i}`),
    ),
  );
  assert.equal((await readReviewState(review)).comments.length, 6);
  const prompt = await preparePrompt({
    review: r,
    provider: 'codex',
    mode: 'apply',
  });
  assert.equal(prompt.comments.length, 6);
  assert.match(prompt.prompt, /Request 5/);
  await writeFile(path.join(r.repo, 'app.ts'), 'export const answer = 99;\n');
  await git(r.repo, ['commit', '-am', 'changed meanwhile']);
  await assert.rejects(
    preparePrompt({ review: r, provider: 'codex', mode: 'apply' }),
    /stale/,
  );
});

test('blocks edits against another checkout and against unseen dirty changes', async (t) => {
  const r = await fixture(t);
  await addComment(await inspect(r), selection, 'Change this.');
  await writeFile(path.join(r.repo, 'app.ts'), 'dirty\n');
  await assert.rejects(
    preparePrompt({ review: r, provider: 'codex', mode: 'apply' }),
    /local changes/,
  );
  await git(r.repo, ['restore', 'app.ts']);
  await git(r.repo, ['switch', 'main']);
  const other = { ...r, head: 'feature' };
  await assert.rejects(
    preparePrompt({ review: other, provider: 'codex', mode: 'apply' }),
    /checkout of the reviewed branch/,
  );
});

test('a general question includes actual patches, not only filenames', async (t) => {
  const r = await fixture(t);
  const prepared = await preparePrompt({
    review: r,
    provider: 'claude',
    mode: 'ask',
    question: 'What changed?',
  });
  assert.match(prepared.prompt, /\+export const answer = 2/);
  assert.match(prepared.prompt, /Answer only/);
});

test('whole-review and file requests reach the agent with their code', async (t) => {
  const r = await fixture(t);
  const review = await inspect(r);
  await addComment(review, { scope: 'review' }, 'Add tests.');
  await addComment(review, { scope: 'file', path: 'app.ts' }, 'Rename this.');
  const { prompt } = await preparePrompt({
    review: r,
    provider: 'codex',
    mode: 'apply',
  });
  assert.match(prompt, /<diff file="app\.ts">[\s\S]*\+export const answer = 2/);
  assert.match(prompt, /Request 1 · the entire review\nAdd tests\./);
  assert.match(prompt, /Request 2 · "app\.ts" \(whole file\)\nRename this\./);
});
