import {
  inspect,
  filePatch,
  reviewPatches,
  fetchRepo,
  importPR,
  refreshPR,
  lookupPullRequest,
  mergeMethods,
  runPullRequestAction,
  type MergeMethod,
  type PullRequestAction,
  listCommits,
  listBranches,
  checkouts,
} from './git';
import { readReviewState, updateReviewState } from './review-state';
import {
  clearRepoStorage,
  inspectReposStorage,
  inspectRepoStorage,
  pruneRepoStorage,
} from './storage';
import { ReviewCache } from './review-cache';
import { workingTrees, type WorkingTreeState } from './git/worktree';
import type {
  Checkout,
  CommitPage,
  FilePatch,
  PullRequest,
  RepoStorageSummary,
  Review,
  ReviewPatch,
  ReviewRequest,
  ReviewState,
  StorageCleanupResult,
} from './types';

type HostParams = {
  init: void;
  checkouts: { repos: string[] };
  workingTrees: { repos: string[]; activeRepo?: string };
  workingReview: { repo: string; path?: string };
  branches: { repo: string; localOnly?: boolean };
  commits: { review: ReviewRequest; offset?: number };
  review: ReviewRequest & { patches?: boolean; preview?: boolean };
  pullRequest: ReviewRequest;
  patch: {
    review: ReviewRequest;
    path: string;
    snapshotId?: string;
    headSha?: string;
    mergeBase?: string;
  };
  patches: { review: ReviewRequest; headSha: string; mergeBase: string };
  viewed: {
    review: ReviewRequest;
    path: string;
    viewed: boolean;
    digest?: string;
    preview?: boolean;
  };
  fetch: { repo: string; review?: ReviewRequest };
  pr: { repo: string; value: string; base?: string };
  mergeMethods: { repo: string; url: string };
  pullRequestAction: { repo: string; url: string; action: PullRequestAction };
  storage: { repos: string[] };
  pruneStorage: { repo: string };
  clearStorage: { repo: string };
};

type HostResults = {
  init: { initial: ReviewRequest | undefined };
  checkouts: (Checkout | null)[];
  workingTrees: (WorkingTreeState | null)[];
  workingReview: {
    review: Review;
    snapshotId: string;
    state: ReviewState;
    path?: string;
    patch?: FilePatch;
  };
  branches: string[];
  commits: CommitPage;
  review: {
    review: Review;
    snapshotId: string;
    patches?: ReviewPatch[];
    state: ReviewState;
  };
  pullRequest: PullRequest | null;
  patch: FilePatch;
  patches: ReviewPatch[];
  viewed: ReviewState;
  fetch: { request: ReviewRequest } | true;
  pr: ReviewRequest;
  mergeMethods: MergeMethod[];
  pullRequestAction: PullRequest;
  storage: RepoStorageSummary[];
  pruneStorage: { summary: RepoStorageSummary; pruned: StorageCleanupResult };
  clearStorage: { summary: RepoStorageSummary; cleared: StorageCleanupResult };
};

type HostMethod = keyof HostParams;

type HostCall =
  | { [M in HostMethod]: [method: M, params: HostParams[M]] }[HostMethod]
  | [method: 'init'];

const REPO_METHODS: ReadonlySet<string> = new Set<HostMethod>([
  'review',
  'workingReview',
  'pullRequest',
  'branches',
  'commits',
  'patch',
  'patches',
  'viewed',
  'fetch',
  'pr',
  'mergeMethods',
  'pullRequestAction',
  'pruneStorage',
  'clearStorage',
]);

function repoOf(params: unknown): unknown {
  if (typeof params !== 'object' || params === null) {
    return undefined;
  }
  if ('review' in params && params.review) {
    return repoOf(params.review);
  }
  return 'repo' in params ? params.repo : undefined;
}

const PRUNE_INTERVAL_MS = 60 * 60 * 1000;

export class HostService {
  private closed = false;
  private reviewCache = new ReviewCache();
  private lastPruned = new Map<string, number>();
  constructor(readonly initial?: ReviewRequest) {}

  private schedulePrune(repo: string) {
    if (this.closed) {
      return;
    }
    const now = Date.now();
    const previous = this.lastPruned.get(repo) ?? 0;
    if (now - previous < PRUNE_INTERVAL_MS) {
      return;
    }
    this.lastPruned.set(repo, now);
    void pruneRepoStorage(repo).catch(() => {});
  }
  call(method: 'init'): Promise<HostResults['init']>;
  call<M extends HostMethod>(
    method: M,
    params: HostParams[M],
  ): Promise<HostResults[M]>;
  async call(...[method, p]: HostCall): Promise<HostResults[HostMethod]> {
    if (this.closed) {
      throw new Error('The local service is closing.');
    }

    // Repository operations require an explicit folder.
    if (REPO_METHODS.has(method)) {
      const repo = repoOf(p);
      if (typeof repo !== 'string' || !repo.trim()) {
        throw new Error('Pass a repository folder.');
      }
    }

    let result: HostResults[HostMethod];
    switch (method) {
      case 'init':
        result = { initial: this.initial };
        break;
      case 'checkouts':
        result = await checkouts(p.repos);
        break;
      case 'workingTrees':
        result = await workingTrees(p.repos, p.activeRepo);
        break;
      case 'workingReview': {
        const review = await inspect({
          repo: p.repo,
          mode: 'working',
          head: 'HEAD',
        });
        const path = review.files.some((file) => file.path === p.path)
          ? p.path
          : review.files[0]?.path;
        const state = await readReviewState(review);
        const patch = path ? await filePatch(review, path) : undefined;
        this.schedulePrune(review.repo);

        result = {
          review,
          snapshotId: this.reviewCache.storeSnapshot(review),
          state,
          path,
          ...(patch ? { patch } : {}),
        };
        break;
      }
      case 'branches':
        result = await listBranches(p.repo, p.localOnly);
        break;
      case 'commits':
        result = await listCommits(p.review, p.offset);
        break;
      case 'review': {
        const review = await inspect(p);
        this.schedulePrune(review.repo);
        // The desktop validates viewed markers against patches as they load.
        // Revalidating every marker here would eagerly read deferred diffs.
        result = {
          review,
          snapshotId: this.reviewCache.storeSnapshot(review),
          ...(p.patches !== false
            ? { patches: await reviewPatches(review) }
            : {}),
          state: await readReviewState(review, p.preview !== true),
        };
        break;
      }
      case 'pullRequest':
        result = (await lookupPullRequest(p)) ?? null;
        break;
      case 'patch': {
        if (p.snapshotId !== undefined) {
          result = await this.reviewCache.patch(
            p.snapshotId,
            p.review.repo,
            p.path,
            p,
          );
          break;
        }
        const review = await inspect(p.review);
        if (
          (p.headSha !== undefined || p.mergeBase !== undefined) &&
          (p.headSha !== review.headSha || p.mergeBase !== review.mergeBase)
        ) {
          throw new Error(
            'The comparison changed while loading. Refresh the review.',
          );
        }

        result = await filePatch(review, p.path);
        break;
      }
      case 'patches': {
        const review = await inspect(p.review);
        if (p.headSha !== review.headSha || p.mergeBase !== review.mergeBase) {
          throw new Error(
            'The comparison changed while loading. Refresh the review.',
          );
        }

        result = await reviewPatches(review);
        break;
      }
      case 'viewed': {
        const review = await inspect(p.review);
        const patch = await filePatch(review, p.path);
        if (p.digest && patch.digest !== p.digest) {
          throw new Error(
            'This file changed while you were reviewing it. Refresh before marking it viewed.',
          );
        }

        result = await updateReviewState(
          review,
          (s) => {
            if (p.viewed) {
              s.viewed[p.path] = patch.digest;
            } else {
              delete s.viewed[p.path];
            }
          },
          p.preview !== true,
        );
        break;
      }
      case 'fetch': {
        const request = p.review && (await refreshPR(await inspect(p.review)));
        if (request) {
          this.lastPruned.set(request.repo, Date.now());
          await pruneRepoStorage(request.repo).catch(() => {});
          result = { request };
          break;
        }
        await fetchRepo(p.repo);
        this.lastPruned.set(p.repo, Date.now());
        await pruneRepoStorage(p.repo).catch(() => {});
        result = true;
        break;
      }
      case 'pr':
        result = await importPR(p.repo, p.value, p.base);
        break;
      case 'mergeMethods':
        result = await mergeMethods(p.repo, p.url);
        break;
      case 'pullRequestAction': {
        const pr = await runPullRequestAction(p.repo, p.url, p.action);
        if (p.action.type === 'merge') {
          this.lastPruned.set(p.repo, Date.now());
          await pruneRepoStorage(p.repo, {
            mergedPrUrl: pr.url || p.url,
            mergedBranch: pr.headRefName,
          }).catch(() => {});
        }
        result = pr;
        break;
      }
      case 'storage':
        result = await inspectReposStorage(p.repos);
        break;
      case 'pruneStorage': {
        const pruned = await pruneRepoStorage(p.repo);
        this.lastPruned.set(p.repo, Date.now());
        result = {
          summary: await inspectRepoStorage(p.repo),
          pruned,
        };
        break;
      }
      case 'clearStorage': {
        const cleared = await clearRepoStorage(p.repo);
        this.lastPruned.set(p.repo, Date.now());
        result = {
          summary: await inspectRepoStorage(p.repo),
          cleared,
        };
        break;
      }
      default:
        throw new Error('Unknown action.');
    }

    return result;
  }
  close() {
    this.closed = true;
    this.reviewCache.clear();
    this.lastPruned.clear();
  }
}
