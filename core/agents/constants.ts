/** Character limits for prompts, diffs, comments, and replayed thread context. */
export const MAX_PROMPT_LENGTH = 400_000;
export const MAX_REVIEW_DIFF_LENGTH = 120_000;
export const MAX_SELECTED_PATCH_LENGTH = 80_000;
export const MAX_COMMENT_PATCH_LENGTH = 50_000;
export const MAX_QUESTION_LENGTH = 20_000;
export const MAX_COMMENT_LENGTH = MAX_QUESTION_LENGTH;

export const MAX_CONTEXT_TURNS = 6;
export const MAX_CONTEXT_QUESTION_LENGTH = 4_000;
export const MAX_CONTEXT_ANSWER_LENGTH = 8_000;

/** Count caps for system prompt file list, whole-review patch reads, and apply batches. */
export const MAX_SYSTEM_PROMPT_FILES = 1_500;
export const MAX_REVIEW_DIFF_FILES = 40;
export const MAX_APPLY_COMMENTS = 50;
