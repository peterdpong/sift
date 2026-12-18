import { mkdir } from 'node:fs/promises';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import type { Review } from './git';
import { filePatch, reviewDigest, runGitText as git } from './git';
import type { AgentReviewState, Comment, Selection } from './agents/types';
import { readJson, serialize, writeJson } from './json-file';

const VIEWED_VALIDATION_CONCURRENCY = 8;

/**
 * Per-review state kept in the repository's Git directory.
 * Viewed markers map a path to the digest of the patch that was viewed.
 */
export type ReviewState = { viewed: Record<string, string> } & AgentReviewState;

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

/** Read the saved state as-is, without checking viewed markers. */
async function readStoredState(file: string): Promise<ReviewState> {
  const state = await readJson<ReviewState>(file, () => ({
    viewed: {},
    comments: [],
  }));
  state.viewed ??= {};
  state.comments ??= [];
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
  selection: Selection | undefined,
  body: string,
  expectedDigest?: string,
): Promise<ReviewState> {
  selection ||= {
    scope: 'review',
    path: '',
    side: 'additions',
    start: 0,
    end: 0,
  };

  if (
    selection.scope &&
    !['lines', 'file', 'review'].includes(selection.scope)
  ) {
    throw new Error('Unknown review scope.');
  }

  const text = body?.trim();
  if (!text || text.length > 20_000) {
    throw new Error('Write a comment between 1 and 20,000 characters.');
  }

  if (selection.scope === 'review' || selection.scope === 'file') {
    const digest =
      selection.scope === 'file'
        ? (await filePatch(review, selection.path)).digest
        : await reviewDigest(review);
    if (expectedDigest && digest !== expectedDigest) {
      throw new Error(
        selection.scope === 'file'
          ? 'This file changed. Refresh before sending feedback.'
          : 'This review changed. Refresh before sending feedback.',
      );
    }

    const comment: Comment = {
      ...selection,
      path: selection.scope === 'file' ? selection.path : '',
      start: 0,
      end: 0,
      id: randomUUID(),
      body: text,
      headSha: review.headSha,
      mergeBase: review.mergeBase,
      digest,
      createdAt: new Date().toISOString(),
      status: 'queued',
    };

    return updateReviewState(review, (state) => {
      state.comments.push(comment);
    });
  }

  if (
    !['additions', 'deletions'].includes(selection.side) ||
    !Number.isInteger(selection.start) ||
    !Number.isInteger(selection.end) ||
    selection.start < 1 ||
    selection.end < selection.start
  ) {
    throw new Error('Select a valid line range first.');
  }

  const patch = await filePatch(review, selection.path);
  if (patch.tooLarge) {
    throw new Error('This file is too large for inline comments.');
  }

  if (expectedDigest && patch.digest !== expectedDigest) {
    throw new Error(
      'This file changed since you selected it. Refresh and select the lines again.',
    );
  }

  if (!visibleLines(patch.patch, selection)) {
    throw new Error(
      'The selected lines are not present on that side of this diff. Refresh and select the visible lines.',
    );
  }

  const comment: Comment = {
    ...selection,
    id: randomUUID(),
    body: text,
    headSha: review.headSha,
    mergeBase: review.mergeBase,
    digest: patch.digest,
    createdAt: new Date().toISOString(),
    status: 'queued',
  };

  return updateReviewState(review, (state) => {
    state.comments.push(comment);
  });
}

/**
 * Whether every line in the selection is shown on its side of the patch.
 * A range that spans a gap between hunks covers lines the reviewer never saw.
 */
function visibleLines(patch: string, selection: Selection) {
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
