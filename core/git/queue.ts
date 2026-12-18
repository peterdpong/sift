import { CommandError, runCommandText, runGitText } from './command';
import {
  isGhPullRequest,
  normalizePullRequest,
  PULL_REQUEST_FIELDS,
  updateCachedPullRequest,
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
      parsed && /^https?:\/\/[^/\s]+\/[^/\s]+\/[^/\s]+$/.test(parsed.url.trim())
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

type QueryRole = Exclude<PullRequestQueueRole, 'both' | 'opened'>;

/** One entry of `gh pr list --json ${PR_QUEUE_FIELDS}`. */
type GhPullRequestQueueEntry = GhPullRequest<
  Omit<PullRequestQueueItem, 'role'>
>;

function isGhPullRequestQueueEntry(
  value: unknown,
): value is GhPullRequestQueueEntry {
  return isGhPullRequest(value);
}

function normalizePullRequestQueueEntry(
  entry: GhPullRequestQueueEntry,
  role: PullRequestQueueRole,
): PullRequestQueueItem {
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
}

function parsePullRequestList(
  output: string,
  role: QueryRole,
): PullRequestQueueItem[] {
  return parseJsonArray(output, isGhPullRequestQueueEntry).map((entry) =>
    normalizePullRequestQueueEntry(entry, role),
  );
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

async function queryPullRequestByNumber(
  cwd: string,
  canonicalRepo: string | undefined,
  number: number,
): Promise<PullRequestQueueItem | undefined> {
  try {
    const output = await runCommandText(
      'gh',
      [
        'pr',
        'view',
        String(number),
        ...(canonicalRepo ? ['--repo', canonicalRepo] : []),
        '--json',
        PR_QUEUE_FIELDS,
      ],
      { cwd, timeout: PR_QUEUE_TIMEOUT_MS },
    );
    const parsed = parseJson(output, isGhPullRequestQueueEntry);
    if (!parsed) {
      return undefined;
    }
    const base = normalizePullRequest(parsed);
    await updateCachedPullRequest(cwd, base).catch(() => {});
    return normalizePullRequestQueueEntry(parsed, 'opened');
  } catch {
    return undefined;
  }
}

/**
 * List open pull requests relevant to the user in this repository:
 * PRs authored by `@me` (prioritized first) and PRs with `review-requested:@me`.
 * Any PR numbers in `includeNumbers` that are no longer in the open queue
 * (for example, an opened PR that was recently merged) are fetched by number
 * so they remain visible in the pull requests section with their current state.
 */
export async function listPullRequestQueue(
  repo: string,
  includeNumbers: number[] = [],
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

  const missingNumbers = [
    ...new Set(
      (Array.isArray(includeNumbers) ? includeNumbers : []).filter(
        (n) => Number.isInteger(n) && n > 0 && !byNumber.has(n),
      ),
    ),
  ];
  if (missingNumbers.length > 0) {
    const extras = await mapLimit(missingNumbers, 4, (number) =>
      queryPullRequestByNumber(root, canonicalRepo, number),
    );
    for (const item of extras) {
      if (item && !byNumber.has(item.number)) {
        byNumber.set(item.number, item);
      }
    }
  }

  const roleRank = (role: PullRequestQueueRole) => {
    switch (role) {
      case 'authored':
      case 'both':
        return 0;
      case 'reviewRequested':
        return 1;
      case 'opened':
        return 2;
    }
  };

  const items = [...byNumber.values()].sort((a, b) => {
    const rankDiff = roleRank(a.role) - roleRank(b.role);
    if (rankDiff !== 0) {
      return rankDiff;
    }
    return b.updatedAt.localeCompare(a.updatedAt) || b.number - a.number;
  });

  return {
    repo: root,
    items,
  };
}
