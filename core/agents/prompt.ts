import type {
  AgentRequest,
  ApplyRequest,
  AskRequest,
  Comment,
  Review,
  Selection,
} from '../types';
import { inspect, filePatch, resolveRef, reviewDigest } from '../git';
import { readReviewState } from '../review-state';
import { describeSelection, parseSelection } from '../selection';
import { threadContext } from '../threads';

import {
  MAX_APPLY_COMMENTS,
  MAX_COMMENT_PATCH_LENGTH,
  MAX_PROMPT_LENGTH,
  MAX_QUESTION_LENGTH,
  MAX_REVIEW_DIFF_FILES,
  MAX_REVIEW_DIFF_LENGTH,
  MAX_SELECTED_PATCH_LENGTH,
} from './constants';
import {
  APPLY_INSTRUCTIONS,
  ASK_INSTRUCTIONS,
  partialDiffNotice,
  systemPrompt,
} from './system-prompt';

type PreparedPrompt = {
  prompt: string;
  review: Review;
  /** The queued comments an apply request sends. Empty for questions. */
  comments: Comment[];
};

export async function preparePrompt(
  request: AgentRequest,
): Promise<PreparedPrompt> {
  if (!['ask', 'apply'].includes(request.mode)) {
    throw new Error('Unknown agent action.');
  }

  const review = await inspect(request.review);
  const comments =
    request.mode === 'apply' ? await queuedComments(review, request) : [];
  const prompt =
    systemPrompt(review) +
    (request.mode === 'ask'
      ? await askPrompt(review, request)
      : await applyPrompt(review, comments));

  if (prompt.length > MAX_PROMPT_LENGTH) {
    throw new Error(
      request.mode === 'apply'
        ? 'This batch has too much code context. Send fewer comments.'
        : 'This request has too much code context. Select a single file or start a new thread.',
    );
  }
  return { prompt, review, comments };
}

function describeTarget(selection: Selection) {
  switch (selection.scope) {
    case 'review':
      return 'the entire review';
    case 'file':
      return `${JSON.stringify(selection.path)} (whole file)`;
    case 'lines':
      return `${JSON.stringify(selection.path)} (${selection.side}, lines ${selection.start}–${selection.end})`;
  }
}

/** As many of the review's file patches as fit in one request. */
async function reviewDiff(review: Review) {
  let text = '';
  let remaining = MAX_REVIEW_DIFF_LENGTH;
  let supplied = 0;
  for (const file of review.files.slice(0, MAX_REVIEW_DIFF_FILES)) {
    const patch = await filePatch(review, file.path);
    if (patch.tooLarge || patch.patch.length > remaining) {
      break;
    }
    text += `\n<diff file=${JSON.stringify(file.path)}>\n${patch.patch}\n</diff>`;
    remaining -= patch.patch.length;
    supplied++;
  }
  return { text, supplied };
}

async function askPrompt(review: Review, request: AskRequest) {
  const question = request.question?.trim();
  if (!question || question.length > MAX_QUESTION_LENGTH) {
    throw new Error(
      `Enter a question (up to ${MAX_QUESTION_LENGTH.toLocaleString('en-US')} characters).`,
    );
  }

  const selection: Selection = request.selection
    ? parseSelection(request.selection)
    : { scope: 'review' };
  let prompt = '';

  if (selection.scope === 'review') {
    const { text, supplied } = await reviewDiff(review);
    prompt += text;
    if (supplied < review.files.length) {
      prompt += `\n${partialDiffNotice('ask', supplied, review.files.length)}`;
    }
  } else {
    const patch = await filePatch(review, selection.path);
    if (request.selectionDigest && request.selectionDigest !== patch.digest) {
      throw new Error(
        'This file changed since you selected it. Refresh and select the lines again.',
      );
    }
    prompt += `\nSelected ${describeTarget(selection)}:\n<diff>\n${patch.patch.slice(0, MAX_SELECTED_PATCH_LENGTH)}\n</diff>`;
  }

  if (request.threadId) {
    prompt += await threadContext(review, request.threadId);
  }
  return `${prompt}\n${ASK_INSTRUCTIONS}\nHuman question: ${question}`;
}

async function queuedComments(review: Review, request: ApplyRequest) {
  if ((await resolveRef(review.repo, 'HEAD')) !== review.headSha) {
    throw new Error(
      review.commitRange
        ? 'Your checkout does not match the selected end commit. Review a range ending at the checked-out commit, or use a checkout at the selected end commit to apply feedback.'
        : 'To apply feedback, open a checkout of the reviewed branch. Sift never switches your current branch.',
    );
  }
  if (review.mode === 'branch' && review.dirty) {
    throw new Error(
      'This checkout has local changes. Switch the review to Working tree, inspect those changes, then queue new feedback.',
    );
  }

  const queued = (await readReviewState(review)).comments.filter(
    (c) =>
      c.status === 'queued' &&
      (!request.commentIds || request.commentIds.includes(c.id)),
  );
  if (!queued.length) {
    throw new Error('There are no queued comments to send.');
  }
  if (queued.length > MAX_APPLY_COMMENTS) {
    throw new Error(
      `Send at most ${MAX_APPLY_COMMENTS} comments in one batch.`,
    );
  }
  return queued;
}

async function applyPrompt(review: Review, comments: Comment[]) {
  let prompt = `\n${APPLY_INSTRUCTIONS}\n`;

  // Whole-review requests share one digest and one copy of the diff.
  let wholeDigest = '';
  if (comments.some((c) => c.selection.scope === 'review')) {
    wholeDigest = await reviewDigest(review);
    const { text, supplied } = await reviewDiff(review);
    prompt += `${text}\n`;
    if (supplied < review.files.length) {
      prompt += `${partialDiffNotice('apply', supplied, review.files.length)}\n`;
    }
  }

  for (const [index, c] of comments.entries()) {
    const patch =
      c.selection.scope === 'review'
        ? undefined
        : await filePatch(review, c.selection.path);
    if (
      c.headSha !== review.headSha ||
      c.mergeBase !== review.mergeBase ||
      c.digest !== (patch?.digest ?? wholeDigest)
    ) {
      throw new Error(
        `Feedback on ${describeSelection(c.selection)} is stale. Remove it and add it again on the current code.`,
      );
    }

    prompt += `\nRequest ${index + 1} · ${describeTarget(c.selection)}\n${c.body}\n`;
    if (patch) {
      prompt += `<diff>\n${patch.patch.slice(0, MAX_COMMENT_PATCH_LENGTH)}\n</diff>\n`;
    }
  }
  return prompt;
}
