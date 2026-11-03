import { providers } from './agents';
import { preparePrompt } from './agents/prompt';
import { AgentRunner } from './agents/runner';
import { flushRunHistory } from './threads';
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
  deleteBranch,
  type DeleteBranchResult,
  checkouts,
  listLocalQueue,
  listPullRequestQueue,
  workingTrees,
  type WorkingTreeState,
} from './git';
import { addComment, readReviewState, updateReviewState } from './review-state';
import { ReviewCache } from './review-cache';
import type {
  AgentRequest,
  AgentRun,
  Checkout,
  CommitPage,
  FilePatch,
  LocalQueue,
  PullRequest,
  PullRequestQueue,
  Review,
  ReviewPatch,
  ReviewRequest,
  ReviewState,
  Selection,
} from './types';

type HostParams = {
  init: void;
  checkouts: { repos: string[] };
  workingTrees: { repos: string[]; activeRepo?: string };
  localQueue: { repo: string };
  pullRequestQueue: { repo: string };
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
  patches: {
    review: ReviewRequest;
    headSha: string;
    mergeBase: string;
    preview?: boolean;
  };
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
  deleteBranch: { repo: string; branch: string; force?: boolean };
  comment: {
    review: ReviewRequest;
    selection: Selection;
    body: string;
    digest?: string;
  };
  archiveThread: { review: ReviewRequest; id: string; archived?: boolean };
  deleteComment: { review: ReviewRequest; id: string };
  prompt: AgentRequest;
  run: AgentRequest;
  runStatus: { id: string };
  cancel: { id: string };
  approve: { id: string; approvalId: string; allow: boolean };
};

type HostResults = {
  init: {
    initial: ReviewRequest | undefined;
    providers: Awaited<ReturnType<typeof providers>>;
  };
  checkouts: (Checkout | null)[];
  workingTrees: (WorkingTreeState | null)[];
  localQueue: LocalQueue;
  pullRequestQueue: PullRequestQueue;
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
  deleteBranch: DeleteBranchResult;
  comment: ReviewState;
  archiveThread: ReviewState;
  deleteComment: ReviewState;
  prompt: { prompt: string };
  run: AgentRun;
  runStatus: AgentRun;
  cancel: true;
  approve: true;
};

type HostMethod = keyof HostParams;

type HostCall =
  | { [M in HostMethod]: [method: M, params: HostParams[M]] }[HostMethod]
  | [method: 'init'];

const REPO_METHODS: ReadonlySet<string> = new Set<HostMethod>([
  'localQueue',
  'pullRequestQueue',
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
  'deleteBranch',
  'comment',
  'archiveThread',
  'deleteComment',
  'prompt',
  'run',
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

export class HostService {
  readonly runner = new AgentRunner();
  private closed = false;
  private reviewCache = new ReviewCache();
  constructor(readonly initial?: ReviewRequest) {}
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
        result = { initial: this.initial, providers: await providers() };
        break;
      case 'checkouts':
        result = await checkouts(p.repos);
        break;
      case 'workingTrees':
        result = await workingTrees(p.repos, p.activeRepo);
        break;
      case 'localQueue':
        result = await listLocalQueue(p.repo);
        break;
      case 'pullRequestQueue':
        result = await listPullRequestQueue(p.repo);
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
        // The desktop validates viewed markers against patches as they load.
        // Revalidating every marker here would eagerly read deferred diffs.
        result = {
          review,
          snapshotId: this.reviewCache.storeSnapshot(review),
          ...(p.patches !== false
            ? { patches: await reviewPatches(review, p.preview === true) }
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
        result = await reviewPatches(review, p.preview === true);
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
          result = { request };
          break;
        }
        await fetchRepo(p.repo);
        result = true;
        break;
      }
      case 'pr':
        result = await importPR(p.repo, p.value, p.base);
        break;
      case 'mergeMethods':
        result = await mergeMethods(p.repo, p.url);
        break;
      case 'pullRequestAction':
        result = await runPullRequestAction(p.repo, p.url, p.action);
        break;
      case 'deleteBranch':
        result = await deleteBranch(p.repo, p.branch, p.force === true);
        break;
      case 'comment':
        result = await addComment(
          await inspect(p.review),
          p.selection,
          p.body,
          p.digest,
        );
        break;
      case 'archiveThread':
        result = await updateReviewState(
          await inspect(p.review),
          (s) => {
            const thread = s.threads.find((t) => t.id === p.id);
            if (thread?.kind !== 'question') {
              throw new Error('Question thread not found.');
            }
            thread.archived = p.archived !== false;
          },
          false,
        );
        break;
      case 'deleteComment':
        result = await updateReviewState(await inspect(p.review), (s) => {
          s.comments = s.comments.filter((c) => c.id !== p.id);
        });
        break;
      case 'prompt':
        result = { prompt: (await preparePrompt(p)).prompt };
        break;
      case 'run': {
        const run = await this.runner.start(p);
        if (this.closed) {
          this.runner.cancel(run.id);
        }
        result = run;
        break;
      }
      case 'runStatus': {
        await flushRunHistory(p.id);
        const run = this.runner.runs.get(p.id);
        if (!run) {
          throw new Error('This run is no longer available.');
        }
        result = run;
        break;
      }
      case 'cancel':
        this.runner.cancel(p.id);
        result = true;
        break;
      case 'approve':
        this.runner.respondToApproval(p.id, p.approvalId, p.allow);
        result = true;
        break;
      default:
        throw new Error('Unknown action.');
    }

    return result;
  }
  close() {
    this.closed = true;
    this.reviewCache.clear();
    this.runner.stopAll();
  }
}
