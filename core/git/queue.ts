import { CommandError, runCommandText, runGitText } from './command';
import {
  isGhPullRequest,
  normalizePullRequest,
  PULL_REQUEST_FIELDS,
  type GhPullRequest,
} from './pull-requests';
import {
  defaultBase,
  excludeOwnBranchTips,
  listBranchTips,
  listRemotes,
  readCheckout,
  rootOf,
  shortBranchName,
  stackBase,
} from './refs';
import { mapLimit, parseJson, parseJsonArray } from './util';
import { readWorkingTreeStatus } from './worktree';
import type {
  LocalBranchItem,
  LocalQueue,
  PullRequestQueue,
  PullRequestQueueItem,
  PullRequestQueueRole,
  WorkingTreeQueueItem,
} from './types';

const PR_QUEUE_LIMIT = 100;
const PR_QUEUE_TIMEOUT_MS = 10_000;
const PR_QUEUE_FIELDS = `${PULL_REQUEST_FIELDS},additions,deletions,changedFiles,reviewDecision`;

const canonicalRepoCache = new Map<string, string>();

type GhRepoView = { url: string };

function isGhRepoView(value: unknown): value is GhRepoView {
  return (
    typeof value === 'object' &&
    value !== null &&
    'url' in value &&
    typeof value.url === 'string'
  );
}

/**
 * Resolve the canonical GitHub repository URL via `gh repo view`.
 * GitHub's PR search API (used by `gh pr list --author` and `--search`) does
 * not reliably follow repository renames when a local remote still points to
 * the old repository name.
 */
async function resolveCanonicalRepo(cwd: string): Promise<string | undefined> {
  const cached = canonicalRepoCache.get(cwd);
  if (cached) {
    return cached;
  }

  try {
    const output = await runCommandText(
      'gh',
      ['repo', 'view', '--json', 'url'],
      { cwd, timeout: PR_QUEUE_TIMEOUT_MS },
    );
    const parsed = parseJson(output, isGhRepoView);
    const url =
      parsed &&
      /^https?:\/\/[^/\s]+\/[^/\s]+\/[^/\s]+$/.test(parsed.url.trim())
        ? parsed.url.trim()
        : undefined;
    if (url) {
      canonicalRepoCache.set(cwd, url);
    }
    return url;
  } catch {
    return undefined;
  }
}

async function readWorkingTreeQueueItem(
  root: string,
): Promise<WorkingTreeQueueItem> {
  const [checkout, status] = await Promise.all([
    readCheckout(root),
    readWorkingTreeStatus(root),
  ]);

  return {
    branch: checkout.branch,
    sha: checkout.sha,
    changedFiles: status.changed.size,
    stagedFiles: status.staged.size,
    unstagedFiles: status.unstaged.size,
    untrackedFiles: status.untracked.size,
    dirty: status.changed.size > 0,
  };
}

/**
 * Inspect the local review queue for a repository: working tree summary and
 * local branches with commit counts relative to their stack parent (when
 * stacked) or the repository's default base.
 */
export async function listLocalQueue(repo: string): Promise<LocalQueue> {
  const root = await rootOf(repo);
  const [{ base, baseSha }, workingTree, rawBranches, remotes, allTips] =
    await Promise.all([
      defaultBase(root),
      readWorkingTreeQueueItem(root),
      runGitText(root, [
        'for-each-ref',
        '--sort=-committerdate',
        '--format=%(refname)%00%(objectname)%00%(HEAD)%00%(upstream:short)%00%(committerdate:iso-strict)%00%(authorname)%00%(subject)',
        'refs/heads',
      ]),
      listRemotes(root).catch(() => []),
      listBranchTips(root).catch(() => []),
    ]);

  const defaultName = shortBranchName(base, remotes);

  const parsed = rawBranches
    .trimEnd()
    .split('\n')
    .filter(Boolean)
    .map((line) => {
      const [
        ref = '',
        sha = '',
        headMarker = '',
        upstream = '',
        updatedAt = '',
        author = '',
        ...subjectParts
      ] = line.split('\0');
      const name = ref.startsWith('refs/heads/')
        ? ref.slice('refs/heads/'.length)
        : ref;
      return {
        name,
        ref,
        sha,
        current: headMarker === '*',
        isDefault: defaultName !== null && name === defaultName,
        upstream: upstream || undefined,
        updatedAt,
        author,
        subject: subjectParts.join('\0'),
      };
    });

  const branches = await mapLimit(
    parsed,
    8,
    async (branch): Promise<LocalBranchItem> => {
      if (branch.sha === baseSha) {
        return { ...branch, ahead: 0, behind: 0 };
      }

      const stacked =
        !branch.isDefault && allTips.length > 0
          ? await stackBase(
              root,
              branch.sha,
              baseSha,
              excludeOwnBranchTips(allTips, branch.sha, [branch.name]),
            ).catch(() => undefined)
          : undefined;
      const comparisonBaseSha = stacked?.sha ?? baseSha;

      try {
        const counts = (
          await runGitText(root, [
            'rev-list',
            '--left-right',
            '--count',
            `${comparisonBaseSha}...${branch.sha}`,
            '--',
          ])
        ).trim();
        const [behindRaw, aheadRaw] = counts.split(/\s+/);
        return {
          ...branch,
          ...(stacked ? { base: stacked.name } : {}),
          ahead: Number(aheadRaw) || 0,
          behind: Number(behindRaw) || 0,
        };
      } catch {
        return {
          ...branch,
          ...(stacked ? { base: stacked.name } : {}),
          ahead: 0,
          behind: 0,
        };
      }
    },
  );

  return {
    repo: root,
    defaultBase: base,
    workingTree,
    branches,
  };
}

type QueryRole = Exclude<PullRequestQueueRole, 'both'>;

/** One entry of `gh pr list --json ${PR_QUEUE_FIELDS}`. */
type GhPullRequestQueueEntry = GhPullRequest<
  Omit<PullRequestQueueItem, 'role'>
>;

function isGhPullRequestQueueEntry(
  value: unknown,
): value is GhPullRequestQueueEntry {
  return isGhPullRequest(value);
}

function parsePullRequestList(
  output: string,
  role: QueryRole,
): PullRequestQueueItem[] {
  return parseJsonArray(output, isGhPullRequestQueueEntry).map((entry) => {
    const reviewDecision =
      typeof entry.reviewDecision === 'string' && entry.reviewDecision.trim()
        ? entry.reviewDecision.trim()
        : undefined;

    return {
      ...normalizePullRequest(entry),
      additions: typeof entry.additions === 'number' ? entry.additions : 0,
      deletions: typeof entry.deletions === 'number' ? entry.deletions : 0,
      changedFiles:
        typeof entry.changedFiles === 'number' ? entry.changedFiles : 0,
      ...(reviewDecision ? { reviewDecision } : {}),
      role,
    };
  });
}

function formatGhUnavailableReason(error: unknown): string {
  if (error instanceof CommandError) {
    if (error.reason === 'missing-executable') {
      return 'Install GitHub CLI (gh) to load pull requests.';
    }
    if (error.reason === 'timeout') {
      return 'Timed out loading pull requests from GitHub.';
    }
    const lower = error.message.toLowerCase();
    if (
      lower.includes('not logged into') ||
      lower.includes('gh auth login') ||
      lower.includes('authentication') ||
      lower.includes('401')
    ) {
      return 'Sign in with gh auth login to load pull requests.';
    }
    if (
      lower.includes('none of the git remotes') ||
      lower.includes('could not determine base repository') ||
      lower.includes('not a git repository') ||
      lower.includes('no git remotes')
    ) {
      return 'No GitHub remote configured for this repository.';
    }
    const firstLine = error.message.split('\n').find((line) => line.trim());
    return firstLine?.trim() || 'Could not load pull requests.';
  }
  return 'Could not load pull requests.';
}

async function queryPullRequests(
  cwd: string,
  canonicalRepo: string | undefined,
  extraArgs: string[],
  role: QueryRole,
): Promise<PullRequestQueueItem[]> {
  const output = await runCommandText(
    'gh',
    [
      'pr',
      'list',
      ...(canonicalRepo ? ['--repo', canonicalRepo] : []),
      '--state',
      'open',
      '--limit',
      String(PR_QUEUE_LIMIT),
      '--json',
      PR_QUEUE_FIELDS,
      ...extraArgs,
    ],
    { cwd, timeout: PR_QUEUE_TIMEOUT_MS },
  );
  return parsePullRequestList(output, role);
}

/**
 * List open pull requests relevant to the user in this repository:
 * PRs authored by `@me` (prioritized first) and PRs with `review-requested:@me`.
 */
export async function listPullRequestQueue(
  repo: string,
): Promise<PullRequestQueue> {
  const root = await rootOf(repo);
  const canonicalRepo = await resolveCanonicalRepo(root);

  const [authoredResult, requestedResult] = await Promise.allSettled([
    queryPullRequests(root, canonicalRepo, ['--author', '@me'], 'authored'),
    queryPullRequests(
      root,
      canonicalRepo,
      ['--search', 'review-requested:@me'],
      'reviewRequested',
    ),
  ]);

  if (
    authoredResult.status === 'rejected' &&
    requestedResult.status === 'rejected'
  ) {
    return {
      repo: root,
      items: [],
      unavailableReason: formatGhUnavailableReason(authoredResult.reason),
    };
  }

  const byNumber = new Map<number, PullRequestQueueItem>();
  if (authoredResult.status === 'fulfilled') {
    for (const item of authoredResult.value) {
      byNumber.set(item.number, item);
    }
  }
  if (requestedResult.status === 'fulfilled') {
    for (const item of requestedResult.value) {
      const existing = byNumber.get(item.number);
      if (existing) {
        existing.role = 'both';
      } else {
        byNumber.set(item.number, item);
      }
    }
  }

  const items = [...byNumber.values()].sort((a, b) => {
    const aMine = a.role === 'authored' || a.role === 'both' ? 0 : 1;
    const bMine = b.role === 'authored' || b.role === 'both' ? 0 : 1;
    if (aMine !== bMine) {
      return aMine - bMine;
    }
    return b.updatedAt.localeCompare(a.updatedAt) || b.number - a.number;
  });

  return {
    repo: root,
    items,
  };
}
