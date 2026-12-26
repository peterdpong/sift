import { randomUUID } from 'node:crypto';
import type {
  AgentRequest,
  AgentRun,
  Comment,
  QuestionThread,
  Review,
  ReviewThread,
  ThreadTurn,
} from './types';
import {
  MAX_CONTEXT_ANSWER_LENGTH,
  MAX_CONTEXT_QUESTION_LENGTH,
  MAX_CONTEXT_TURNS,
} from './agents/constants';
import { liveRuns, readReviewState, updateReviewState } from './review-state';
import { describeSelection, parseSelection } from './selection';

const FLUSH_INTERVAL_MS = 750;

const active = new Map<string, { flush(): Promise<void> }>();

async function continuableThread(
  review: Review,
  id: string,
): Promise<QuestionThread> {
  const thread = (await readReviewState(review, false)).threads.find(
    (t) => t.id === id,
  );
  if (thread?.kind !== 'question') {
    throw new Error('This question thread is unavailable.');
  }

  if (
    thread.headSha !== review.headSha ||
    thread.mergeBase !== review.mergeBase
  ) {
    throw new Error(
      'This thread belongs to an earlier revision. Start a new question for the current code.',
    );
  }

  return thread;
}

export async function threadContext(review: Review, id: string) {
  const thread = await continuableThread(review, id);
  return (
    '\nPrevious messages in this discussion:\n' +
    thread.turns
      .slice(-MAX_CONTEXT_TURNS)
      .map(
        (turn) =>
          `Human: ${turn.question.slice(0, MAX_CONTEXT_QUESTION_LENGTH)}\nAgent: ${
            // Agents narrate first and conclude last, so keep the end.
            turn.events
              .filter((e) => e.kind === 'message')
              .map((e) => e.text)
              .join('\n')
              .slice(-MAX_CONTEXT_ANSWER_LENGTH)
          }`,
      )
      .join('\n\n') +
    '\n'
  );
}

function newThread(
  review: Review,
  request: AgentRequest,
  run: AgentRun,
  question: string,
  changes: Comment[],
): ReviewThread {
  const base = {
    id: randomUUID(),
    body: question,
    headSha: review.headSha,
    mergeBase: review.mergeBase,
    createdAt: run.startedAt,
    updatedAt: run.startedAt,
    turns: [],
  };

  if (request.mode === 'ask') {
    return {
      ...base,
      kind: 'question',
      target: request.selection && {
        selection: parseSelection(request.selection),
        ...(request.selectionDigest ? { digest: request.selectionDigest } : {}),
      },
    };
  }

  const only = changes.length === 1 ? changes[0] : undefined;
  return {
    ...base,
    kind: 'change',
    target: only && {
      selection: parseSelection(only.selection),
      digest: only.digest,
    },
    changes: structuredClone(changes),
  };
}

/**
 * Save a run as a turn in its thread, updating it until `finish`.
 * `changes` are the comments an apply run was asked to address.
 */
export async function createRunHistory(
  review: Review,
  request: AgentRequest,
  run: AgentRun,
  changes: Comment[] = [],
) {
  const question =
    request.mode === 'ask'
      ? request.question?.trim()
      : changes
          .map((c) => `${describeSelection(c.selection)}\n${c.body}`)
          .join('\n\n');
  if (!question) {
    throw new Error(
      request.mode === 'ask'
        ? 'Write a question first.'
        : 'There are no comments to apply.',
    );
  }

  const initial =
    request.mode === 'ask' && request.threadId
      ? await continuableThread(review, request.threadId)
      : newThread(review, request, run, question, changes);
  const { id } = initial;

  let dirty = true;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let writes = Promise.resolve();

  const cancelTimer = () => {
    if (timer) {
      clearTimeout(timer);
      timer = undefined;
    }
  };

  const flush = (force = false) => {
    cancelTimer();
    if (!dirty && !force) {
      return writes;
    }
    dirty = false;

    const turn: ThreadTurn = {
      id: run.id,
      question,
      provider: request.provider,
      startedAt: run.startedAt,
      status: run.status,
      events: structuredClone(run.events),
    };

    writes = writes
      .catch(() => {})
      .then(async () => {
        const saved = await updateReviewState(
          review,
          (state) => {
            let thread = state.threads.find((t) => t.id === id);
            if (!thread) {
              thread = structuredClone(initial);
              state.threads.push(thread);
            }

            const index = thread.turns.findIndex((t) => t.id === run.id);
            if (index < 0) {
              thread.turns.push(turn);
            } else {
              thread.turns[index] = turn;
            }

            thread.updatedAt = new Date().toISOString();
          },
          false,
        );

        run.thread = saved.threads.find((t) => t.id === id);
      })
      .catch((error) => {
        dirty = true;
        throw error;
      });

    return writes;
  };

  const schedule = () => {
    dirty = true;
    if (timer) {
      return;
    }
    timer = setTimeout(() => {
      timer = undefined;
      void flush().catch(() => {});
    }, FLUSH_INTERVAL_MS);
    timer.unref();
  };

  // Mark the run live first so reads never see its saved turn as interrupted.
  liveRuns.add(run.id);
  active.set(run.id, { flush: () => flush() });
  try {
    await flush();
  } catch (error) {
    active.delete(run.id);
    liveRuns.delete(run.id);
    throw error;
  }

  const session =
    initial.kind === 'question'
      ? initial.sessions?.[request.provider]
      : undefined;

  return {
    /** The provider session to resume when this run continues a thread. */
    sessionId: session?.id,

    schedule,

    async saveSession(sessionId: string) {
      await updateReviewState(
        review,
        (state) => {
          const thread = state.threads.find((t) => t.id === id);
          if (thread?.kind === 'question') {
            thread.sessions = {
              ...thread.sessions,
              [request.provider]: {
                id: sessionId,
                headSha: review.headSha,
                mergeBase: review.mergeBase,
                updatedAt: new Date().toISOString(),
              },
            };
          }
        },
        false,
      );
    },

    async finish() {
      cancelTimer();

      try {
        await flush(true);
      } catch (error: any) {
        run.events.push({
          kind: 'error',
          text: `Could not save the conversation: ${error.message}`,
        });
      } finally {
        active.delete(run.id);
        liveRuns.delete(run.id);
      }
    },
  };
}

export async function flushRunHistory(id: string) {
  await active.get(id)?.flush();
}

export function hasPendingHistories() {
  return active.size > 0;
}
