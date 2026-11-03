import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import path from 'node:path';
import { tmpdir } from 'node:os';
import { runGitText as git, inspect, filePatch } from '../core/git';
import {
  readReviewState,
  addComment,
  updateReviewState,
} from '../core/review-state';
import {
  MAX_APPLY_COMMENTS,
  MAX_COMMENT_LENGTH,
  MAX_COMMENT_PATCH_LENGTH,
  MAX_CONTEXT_ANSWER_LENGTH,
  MAX_CONTEXT_QUESTION_LENGTH,
  MAX_CONTEXT_TURNS,
  MAX_PROMPT_LENGTH,
  MAX_QUESTION_LENGTH,
  MAX_REVIEW_DIFF_LENGTH,
  MAX_SELECTED_PATCH_LENGTH,
} from '../core/agents/constants';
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

test('rejects stale selection while queuing a working-tree comment', async (t) => {
  const r = { ...(await fixture(t)), mode: 'working' as const };
  const review = await inspect(r);
  const old = await filePatch(review, 'app.ts');
  await writeFile(path.join(r.repo, 'app.ts'), 'changed\n');
  await assert.rejects(
    addComment(await inspect(r), selection, 'Fix', old.digest),
    /changed since you selected/,
  );
});

test('comments on lines outside the diff are rejected', async (t) => {
  const review = await inspect(await fixture(t));
  await assert.rejects(
    addComment(review, { ...selection, start: 999, end: 1000 }, 'No such line'),
    /not present/,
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

test('prompt and context limits fit inside the total prompt cap', () => {
  assert.equal(MAX_QUESTION_LENGTH, MAX_COMMENT_LENGTH);
  assert.ok(MAX_COMMENT_PATCH_LENGTH <= MAX_SELECTED_PATCH_LENGTH);
  assert.ok(MAX_SELECTED_PATCH_LENGTH <= MAX_REVIEW_DIFF_LENGTH);

  const maxThreadContext =
    MAX_CONTEXT_TURNS *
    (MAX_CONTEXT_QUESTION_LENGTH + MAX_CONTEXT_ANSWER_LENGTH);
  assert.ok(
    MAX_REVIEW_DIFF_LENGTH + maxThreadContext + MAX_QUESTION_LENGTH <
      MAX_PROMPT_LENGTH,
  );
  assert.ok(
    MAX_SELECTED_PATCH_LENGTH + maxThreadContext + MAX_QUESTION_LENGTH <
      MAX_PROMPT_LENGTH,
  );
});

test('rejects oversized questions and oversized apply comment batches', async (t) => {
  const r = await fixture(t);
  await assert.rejects(
    preparePrompt({
      review: r,
      provider: 'claude',
      mode: 'ask',
      question: 'x'.repeat(MAX_QUESTION_LENGTH + 1),
    }),
    /up to 20,000 characters/,
  );

  const review = await inspect(r);
  const { comments } = await addComment(review, selection, 'Seed comment');
  const seed = comments[0];
  await updateReviewState(review, (state) => {
    state.comments = Array.from({ length: MAX_APPLY_COMMENTS + 1 }, (_, i) => ({
      ...seed,
      id: `comment-${i}`,
    }));
  });

  await assert.rejects(
    preparePrompt({ review: r, provider: 'codex', mode: 'apply' }),
    new RegExp(`at most ${MAX_APPLY_COMMENTS} comments`),
  );
});

test('truncates large patches per mode and enforces whole-review and total prompt caps', async (t) => {
  const r = await fixture(t);
  // ~90k-char patch per file: exceeds per-file slice caps and, across two files, MAX_REVIEW_DIFF_LENGTH.
  const body =
    Array.from(
      { length: 1_500 },
      (_, i) => `export const line_${i} = '${'a'.repeat(35)}';`,
    ).join('\n') + '\n';
  await writeFile(path.join(r.repo, 'large-a.ts'), body);
  await writeFile(path.join(r.repo, 'large-b.ts'), body);
  await git(r.repo, ['add', 'large-a.ts', 'large-b.ts']);
  await git(r.repo, ['commit', '-m', 'add large files']);

  const selectedAsk = await preparePrompt({
    review: r,
    provider: 'claude',
    mode: 'ask',
    question: 'Explain this file.',
    selection: { scope: 'file', path: 'large-a.ts' },
  });
  const askDiffMatch = selectedAsk.prompt.match(/<diff>\n([\s\S]*?)\n<\/diff>/);
  assert.ok(askDiffMatch);
  assert.equal(askDiffMatch[1].length, MAX_SELECTED_PATCH_LENGTH);

  const wholeAsk = await preparePrompt({
    review: r,
    provider: 'claude',
    mode: 'ask',
    question: 'Summarize changes.',
  });
  assert.match(wholeAsk.prompt, /Only 2 of 3 file patches fit in this request/);

  const review = await inspect(r);
  const { comments } = await addComment(
    review,
    { scope: 'file', path: 'large-a.ts' },
    'Refactor this.',
  );
  const singleApply = await preparePrompt({
    review: r,
    provider: 'codex',
    mode: 'apply',
  });
  const applyDiffMatch = singleApply.prompt.match(
    /<diff>\n([\s\S]*?)\n<\/diff>/,
  );
  assert.ok(applyDiffMatch);
  assert.equal(applyDiffMatch[1].length, MAX_COMMENT_PATCH_LENGTH);

  const overflowCount = Math.ceil(MAX_PROMPT_LENGTH / MAX_COMMENT_PATCH_LENGTH);
  await updateReviewState(review, (state) => {
    state.comments = Array.from({ length: overflowCount + 1 }, (_, i) => ({
      ...comments[0],
      id: `big-${i}`,
    }));
  });
  await assert.rejects(
    preparePrompt({ review: r, provider: 'codex', mode: 'apply' }),
    /too much code context/,
  );
});
