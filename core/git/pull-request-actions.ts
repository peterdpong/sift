import { CommandError, runCommandText, runGitText } from './command';
import { rootOf } from './refs';
import type { PullRequest } from './types';

export const MERGE_METHODS = ['squash', 'merge', 'rebase'] as const;
export type MergeMethod = (typeof MERGE_METHODS)[number];

export const BRANCH_DELETE_TARGETS = ['local', 'remote', 'both'] as const;
export type BranchDeleteTarget = (typeof BRANCH_DELETE_TARGETS)[number];

export interface PullRequestBranchStatus {
  local: boolean;
  localCheckedOut: boolean;
  remote: boolean;
}

export type PullRequestAction =
  | { type: 'ready' }
  | { type: 'draft' }
  | { type: 'merge'; method: MergeMethod };

const PULL_REQUEST_URL = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/pull\/\d+$/;
const PULL_REQUEST_FIELDS =
  'number,title,body,author,state,isDraft,headRefName,baseRefName,updatedAt,url';

function repositoryOf(url: string) {
  const match = PULL_REQUEST_URL.exec(url);
  if (!match) {
    throw new Error('Pull request actions need a github.com pull request URL.');
  }
  return match[1];
}

export function assertBranchName(branch: string): string {
  if (
    typeof branch !== 'string' ||
    !branch ||
    branch === 'HEAD' ||
    branch.startsWith('-') ||
    branch.startsWith('/') ||
    branch.endsWith('/') ||
    branch.startsWith('.') ||
    branch.endsWith('.') ||
    branch.endsWith('.lock') ||
    branch.includes('//') ||
    branch.includes('..') ||
    branch.includes('@{') ||
    /[\0-\x1f\x7f ~^:?*[\\\s]/.test(branch)
  ) {
    throw new Error('Invalid branch name.');
  }
  return branch;
}

function encodeBranchPath(branch: string): string {
  return branch.split('/').map(encodeURIComponent).join('/');
}

async function hasLocalBranch(root: string, branch: string): Promise<boolean> {
  try {
    await runGitText(root, [
      'show-ref',
      '--verify',
      '--quiet',
      `refs/heads/${branch}`,
    ]);
    return true;
  } catch {
    return false;
  }
}

async function isBranchCheckedOut(
  root: string,
  branch: string,
): Promise<boolean> {
  try {
    const output = await runGitText(root, ['worktree', 'list', '--porcelain']);
    const target = `branch refs/heads/${branch}`;
    return output.split('\n').some((line) => line.trim() === target);
  } catch {
    try {
      const current = (
        await runGitText(root, ['branch', '--show-current'])
      ).trim();
      return current === branch;
    } catch {
      return false;
    }
  }
}

async function hasRemoteBranch(
  root: string,
  repository: string,
  branch: string,
): Promise<boolean> {
  try {
    await runCommandText(
      'gh',
      ['api', `repos/${repository}/git/ref/heads/${encodeBranchPath(branch)}`],
      root,
    );
    return true;
  } catch (error) {
    if (
      error instanceof CommandError &&
      /\b404\b|not found/i.test(error.message)
    ) {
      return false;
    }
    throw error;
  }
}

async function pruneRemoteTrackingRef(
  root: string,
  repository: string,
  branch: string,
) {
  try {
    const output = await runGitText(root, ['remote', '-v']);
    const remotes = new Set<string>();
    const repoLower = repository.toLowerCase();
    for (const line of output.split('\n')) {
      const match = /^(\S+)\s+(\S+)\s+\(fetch\)$/.exec(line.trim());
      if (!match) {
        continue;
      }
      const [, remote, remoteUrl] = match;
      const ghMatch = /github\.com[:/]([^/]+\/[^/]+?)(?:\.git)?$/i.exec(
        remoteUrl,
      );
      if (ghMatch && ghMatch[1].toLowerCase() === repoLower) {
        remotes.add(remote);
      }
    }
    for (const remote of remotes) {
      await runGitText(root, [
        'update-ref',
        '-d',
        `refs/remotes/${remote}/${branch}`,
      ]).catch(() => {});
    }
  } catch {
    // Best-effort cleanup of cached remote-tracking refs.
  }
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
  const settings = JSON.parse(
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
  );
  const allowed: Record<MergeMethod, unknown> = {
    squash: settings.squashMergeAllowed,
    merge: settings.mergeCommitAllowed,
    rebase: settings.rebaseMergeAllowed,
  };
  return MERGE_METHODS.filter((method) => allowed[method] === true);
}

export async function pullRequestBranchStatus(
  repo: string,
  url: string,
  branch: string,
): Promise<PullRequestBranchStatus> {
  const root = await rootOf(repo);
  const repository = repositoryOf(url);
  const name = assertBranchName(branch);
  const [local, remote] = await Promise.all([
    hasLocalBranch(root, name),
    hasRemoteBranch(root, repository, name),
  ]);
  const localCheckedOut = local ? await isBranchCheckedOut(root, name) : false;
  return { local, localCheckedOut, remote };
}

export async function deletePullRequestBranch(
  repo: string,
  url: string,
  branch: string,
  target: BranchDeleteTarget,
): Promise<PullRequestBranchStatus> {
  if (!BRANCH_DELETE_TARGETS.includes(target)) {
    throw new Error('Unknown branch delete target.');
  }
  const root = await rootOf(repo);
  const repository = repositoryOf(url);
  const name = assertBranchName(branch);

  if (target === 'remote' || target === 'both') {
    await runCommandText(
      'gh',
      [
        'api',
        '-X',
        'DELETE',
        `repos/${repository}/git/refs/heads/${encodeBranchPath(name)}`,
      ],
      root,
    );
    await pruneRemoteTrackingRef(root, repository, name);
  }
  if (target === 'local' || target === 'both') {
    await runGitText(root, ['branch', '-D', '--', name]);
  }
  return pullRequestBranchStatus(repo, url, name);
}

export async function runPullRequestAction(
  repo: string,
  url: string,
  action: PullRequestAction,
): Promise<PullRequest> {
  const root = await rootOf(repo);
  await runCommandText('gh', pullRequestActionArgs(url, action), root);
  const details = JSON.parse(
    await runCommandText(
      'gh',
      ['pr', 'view', url, '--json', PULL_REQUEST_FIELDS],
      root,
    ),
  );
  return { ...details, author: details.author?.login || 'Unknown author' };
}
