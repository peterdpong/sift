import { runCommandText } from './command';
import {
  isGhPullRequest,
  normalizePullRequest,
  PULL_REQUEST_FIELDS,
  updateCachedPullRequest,
} from './pull-requests';
import { rootOf } from './refs';
import { parseJson } from './util';
import type { PullRequest } from './types';

export const MERGE_METHODS = ['squash', 'merge', 'rebase'] as const;
export type MergeMethod = (typeof MERGE_METHODS)[number];

export type PullRequestAction =
  | { type: 'ready' }
  | { type: 'draft' }
  | { type: 'merge'; method: MergeMethod };

const PULL_REQUEST_URL = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/pull\/\d+$/;

type GhRepoMergeSettings = {
  squashMergeAllowed?: boolean;
  mergeCommitAllowed?: boolean;
  rebaseMergeAllowed?: boolean;
};

function isGhRepoMergeSettings(value: unknown): value is GhRepoMergeSettings {
  return typeof value === 'object' && value !== null;
}

function repositoryOf(url: string) {
  const match = PULL_REQUEST_URL.exec(url);
  if (!match) {
    throw new Error('Pull request actions need a github.com pull request URL.');
  }
  return match[1];
}

export function pullRequestActionArgs(
  url: string,
  action: PullRequestAction,
): string[] {
  repositoryOf(url);
  switch (action?.type) {
    case 'ready':
      return ['pr', 'ready', url];
    case 'draft':
      return ['pr', 'ready', '--undo', url];
    case 'merge':
      if (!MERGE_METHODS.includes(action.method)) {
        throw new Error('Unknown merge method.');
      }
      return ['pr', 'merge', `--${action.method}`, url];
    default:
      throw new Error('Unknown pull request action.');
  }
}

export async function mergeMethods(
  repo: string,
  url: string,
): Promise<MergeMethod[]> {
  const root = await rootOf(repo);
  const parsed = parseJson(
    await runCommandText(
      'gh',
      [
        'repo',
        'view',
        repositoryOf(url),
        '--json',
        'squashMergeAllowed,mergeCommitAllowed,rebaseMergeAllowed',
      ],
      root,
    ),
    isGhRepoMergeSettings,
  );
  if (!parsed) {
    return [];
  }
  const allowed: Record<MergeMethod, boolean | undefined> = {
    squash: parsed.squashMergeAllowed,
    merge: parsed.mergeCommitAllowed,
    rebase: parsed.rebaseMergeAllowed,
  };
  return MERGE_METHODS.filter((method) => allowed[method] === true);
}

export async function runPullRequestAction(
  repo: string,
  url: string,
  action: PullRequestAction,
): Promise<PullRequest> {
  const root = await rootOf(repo);
  await runCommandText('gh', pullRequestActionArgs(url, action), root);
  const parsed = parseJson(
    await runCommandText(
      'gh',
      ['pr', 'view', url, '--json', PULL_REQUEST_FIELDS],
      root,
    ),
    isGhPullRequest,
  );
  if (!parsed) {
    throw new Error('Could not parse pull request metadata from GitHub.');
  }
  const normalized = normalizePullRequest(parsed);
  await updateCachedPullRequest(root, normalized).catch(() => {});
  return normalized;
}
