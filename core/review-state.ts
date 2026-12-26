import { mkdir } from 'node:fs/promises';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import type { Review } from './git';
import { filePatch, reviewDigest, runGitText as git } from './git';
import { readJson, serialize, writeJson } from './json-file';
import type { Comment, ReviewState, Selection } from './review-types';
import { MAX_COMMENT_LENGTH } from './agents/constants';
import { parseSelection } from './selection';

const VIEWED_VALIDATION_CONCURRENCY = 8;

/** Runs owned by this process. Their saved turns are still in progress. */
export const liveRuns = new Set<string>();

// Git directory lookups, keyed by repository root.
const reviewStateDirs = new Map<string, Promise<string>>();

function reviewStateDir(repo: string) {
  let dir = reviewStateDirs.get(repo);
  if (!dir) {
    dir = (async () => {
      const gitDir = (
        await git(repo, ['rev-parse', '--absolute-git-dir'])
      ).trim();
      const dir = path.join(gitDir, 'sift');
      await mkdir(dir, { recursive: true });
      return dir;
    })();

    dir.catch(() => reviewStateDirs.delete(repo));
    reviewStateDirs.set(repo, dir);
  }

  return dir;
}

async function reviewStatePath(review: Review) {
  return path.join(
    await reviewStateDir(review.repo),
    `${review.scopeKey}.json`,
  );
}

/**
 * Read the saved state without checking viewed markers. A turn saved as
 * running with no live run was cut off when its process exited.
 */
async function readStoredState(file: string): Promise<ReviewState> {
  const state = await readJson<ReviewState>(file, () => ({
    viewed: {},
    comments: [],
    threads: [],
  }));
  state.viewed ??= {};
  state.comments ??= [];
  state.threads ??= [];

  for (const turn of state.threads.flatMap((thread) => thread.turns)) {
    if (turn.status === 'running' && !liveRuns.has(turn.id)) {
      turn.status = 'interrupted';
    }
  }

  return state;
}

/** Drop markers for `names` whose file changed or left the review. */
async function dropStaleMarkers(
  review: Review,
  state: ReviewState,
  names = Object.keys(state.viewed),
): Promise<ReviewState> {
  for (let i = 0; i < names.length; i += VIEWED_VALIDATION_CONCURRENCY) {
    await Promise.all(
      names.slice(i, i + VIEWED_VALIDATION_CONCURRENCY).map(async (name) => {
        const viewed = state.viewed[name];
        try {
          if (!viewed || (await filePatch(review, name)).digest !== viewed) {
            delete state.viewed[name];
          }
        } catch {
          delete state.viewed[name];
        }
      }),
    );
  }

  return state;
}

export async function readReviewState(
  review: Review,
  validateViewed = true,
): Promise<ReviewState> {
  const state = await readStoredState(await reviewStatePath(review));
  return validateViewed ? dropStaleMarkers(review, state) : state;
}

/**
 * Apply `change` to the saved state. Only check markers added or changed
 * by this update.
 */
export async function updateReviewState(
  review: Review,
  change: (state: ReviewState) => void,
  validateViewed = true,
): Promise<ReviewState> {
  let before: ReviewState['viewed'] = {};
  const state = await serialize(
    `${review.repo}\0${review.scopeKey}`,
    async () => {
      const file = await reviewStatePath(review);
      const state = await readStoredState(file);
      before = { ...state.viewed };
      change(state);
      await writeJson(file, state);
      return state;
    },
  );

  // Check markers after the write so the git diffs don't hold up the queue.
  const changed = Object.keys(state.viewed).filter(
    (name) => state.viewed[name] !== before[name],
  );

  return validateViewed ? dropStaleMarkers(review, state, changed) : state;
}

export async function addComment(
  review: Review,
  selection: Selection,
  body: string,
  expectedDigest?: string,
): Promise<ReviewState> {
  const target = parseSelection(selection);

  const text = body?.trim();
  if (!text || text.length > MAX_COMMENT_LENGTH) {
    throw new Error(
      `Write a comment between 1 and ${MAX_COMMENT_LENGTH.toLocaleString('en-US')} characters.`,
    );
  }

  const comment: Comment = {
    id: randomUUID(),
    selection: target,
    body: text,
    headSha: review.headSha,
    mergeBase: review.mergeBase,
    digest: await commentDigest(review, target, expectedDigest),
    createdAt: new Date().toISOString(),
    status: 'queued',
  };

  return updateReviewState(review, (state) => {
    state.comments.push(comment);
  });
}

/** Digest the selected code, rejecting selections the reviewer can't see now. */
async function commentDigest(
  review: Review,
  selection: Selection,
  expected?: string,
): Promise<string> {
  if (selection.scope === 'review') {
    const digest = await reviewDigest(review);
    if (expected && digest !== expected) {
      throw new Error('This review changed. Refresh before sending feedback.');
    }
    return digest;
  }

  const patch = await filePatch(review, selection.path);
  if (selection.scope === 'file') {
    if (expected && patch.digest !== expected) {
      throw new Error('This file changed. Refresh before sending feedback.');
    }
    return patch.digest;
  }

  if (patch.tooLarge) {
    throw new Error('This file is too large for inline comments.');
  }

  if (expected && patch.digest !== expected) {
    throw new Error(
      'This file changed since you selected it. Refresh and select the lines again.',
    );
  }

  if (!visibleLines(patch.patch, selection)) {
    throw new Error(
      'The selected lines are not present on that side of this diff. Refresh and select the visible lines.',
    );
  }

  return patch.digest;
}

/**
 * Whether every line in the selection is shown on its side of the patch.
 * A range that spans a gap between hunks covers lines the reviewer never saw.
 */
function visibleLines(
  patch: string,
  selection: Extract<Selection, { scope: 'lines' }>,
) {
  const valid = new Set<number>();
  let oldLine = 0;
  let newLine = 0;
  let inHunk = false;

  for (const line of patch.split('\n')) {
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
    if (hunk) {
      oldLine = Number(hunk[1]);
      newLine = Number(hunk[2]);
      inHunk = true;
      continue;
    }

    if (!inHunk) {
      continue;
    }

    if (line.startsWith(' ')) {
      valid.add(selection.side === 'deletions' ? oldLine : newLine);
      oldLine++;
      newLine++;
    } else if (line.startsWith('+')) {
      if (selection.side === 'additions') {
        valid.add(newLine);
      }
      newLine++;
    } else if (line.startsWith('-')) {
      if (selection.side === 'deletions') {
        valid.add(oldLine);
      }
      oldLine++;
    }
  }

  // Bail out before looping over a range larger than anything visible.
  if (selection.end - selection.start + 1 > valid.size) {
    return false;
  }

  for (let line = selection.start; line <= selection.end; line++) {
    if (!valid.has(line)) {
      return false;
    }
  }

  return true;
}
