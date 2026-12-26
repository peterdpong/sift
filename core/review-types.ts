import type {
  AgentApproval,
  AgentEvent,
  AgentMode,
  Provider,
  RunStatus,
} from './agents/types';
import type { ReviewRequest } from './git/types';

export type Revision = { headSha: string; mergeBase: string };

export type DiffSide = 'additions' | 'deletions';

export type Selection =
  | { scope: 'review' }
  | { scope: 'file'; path: string }
  | {
      scope: 'lines';
      path: string;
      side: DiffSide;
      start: number;
      end: number;
    };

export type Comment = Revision & {
  id: string;
  selection: Selection;
  body: string;
  /** Covers the selected file, or every file for a whole-review comment. */
  digest: string;
  createdAt: string;
  status: 'queued' | 'sent';
};

export type AgentSession = Revision & { id: string; updatedAt: string };

/** `interrupted` turns were still running when their process went away. */
export type TurnStatus = RunStatus | 'interrupted';

export type ThreadTurn = {
  id: string;
  question: string;
  provider: Provider;
  startedAt: string;
  status: TurnStatus;
  events: AgentEvent[];
};

export type ThreadTarget = {
  selection: Selection;
  digest?: string;
};

type ThreadBase = Revision & {
  id: string;
  body: string;
  target?: ThreadTarget;
  createdAt: string;
  updatedAt: string;
  turns: ThreadTurn[];
};

export type QuestionThread = ThreadBase & {
  kind: 'question';
  archived?: boolean;
  sessions?: Partial<Record<Provider, AgentSession>>;
};

/** One request to apply feedback, with the comments as they were when sent. */
export type ChangeThread = ThreadBase & {
  kind: 'change';
  changes: Comment[];
};

export type ReviewThread = QuestionThread | ChangeThread;

/**
 * Per-review state kept in the repository's Git directory.
 * Viewed markers map a path to the digest of the patch that was viewed.
 */
export type ReviewState = {
  viewed: Record<string, string>;
  comments: Comment[];
  threads: ReviewThread[];
};

type AgentRequestBase = { review: ReviewRequest; provider: Provider };

export type AskRequest = AgentRequestBase & {
  mode: 'ask';
  question: string;
  selection?: Selection;
  selectionDigest?: string;
  threadId?: string;
};

export type ApplyRequest = AgentRequestBase & {
  mode: 'apply';
  /** Every queued comment when omitted. */
  commentIds?: string[];
};

export type AgentRequest = AskRequest | ApplyRequest;

export type AgentRun = {
  id: string;
  status: RunStatus;
  events: AgentEvent[];
  approvals: AgentApproval[];
  sessionId?: string;
  startedAt: string;
  mode: AgentMode;
  thread?: ReviewThread;
};
