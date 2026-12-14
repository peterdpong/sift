import type { Provider, Review, ReviewPatch } from './types';
import {
  extractJsonObject,
  readAnalysisCache,
  reviewDigest,
  runReadOnlyAgentPrompt,
  writeAnalysisCache,
  type AgentPromptRunner,
  type AnalysisMode,
} from './review-analysis';

export type IntentSliceTier = 'core' | 'supporting' | 'risk' | 'test';
export type IntentRisk = 'low' | 'medium' | 'high';

export type IntentDiffLine = {
  kind: 'context' | 'add' | 'del' | 'hunk';
  oldLine?: number;
  newLine?: number;
  text: string;
};

export type IntentSlice = {
  id: string;
  path: string;
  tier: IntentSliceTier;
  rationale: string;
  startLine: number;
  endLine: number;
  added: number;
  removed: number;
  lines: IntentDiffLine[];
};

export type IntentChapter = {
  id: string;
  title: string;
  summary: string;
  slices: IntentSlice[];
};

export type OutsideIntentItem = {
  id: string;
  title: string;
  reason: string;
  risk: IntentRisk;
  path: string;
  startLine?: number;
  endLine?: number;
};

export type IntentMechanicalFile = {
  path: string;
  reason: string;
  added: number;
  removed: number;
};

export type IntentCoverage = {
  shownLines: number;
  totalLines: number;
  shownFiles: number;
  totalFiles: number;
  mechanicalLines: number;
  mechanicalFiles: number;
};

export type ReviewIntent = {
  version: 1;
  digest: string;
  generatedAt: string;
  source: 'agent' | 'heuristic';
  provider?: string;
  providerLabel?: string;
  note?: string;
  summary: string;
  outsideIntent: OutsideIntentItem[];
  chapters: IntentChapter[];
  mechanical: IntentMechanicalFile[];
  coverage: IntentCoverage;
};

export type ParsedHunk = {
  header: string;
  oldStart: number;
  oldCount: number;
  newStart: number;
  newCount: number;
  lines: IntentDiffLine[];
  changedLines: number;
};

const MAX_PROMPT_PATCH_CHARS = 36_000;
const MAX_SLICE_LINES = 44;

const HUNK_HEADER = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(.*)$/;

/**
 * Parse a unified git diff patch into hunks with exact 1-based line numbers.
 */
export function parsePatchHunks(patch: string): ParsedHunk[] {
  if (!patch) {
    return [];
  }
  const hunks: ParsedHunk[] = [];
  let current: ParsedHunk | null = null;
  let oldLine = 0;
  let newLine = 0;

  for (const rawLine of patch.split(/\r?\n/)) {
    const match = HUNK_HEADER.exec(rawLine);
    if (match) {
      const oldStart = Number(match[1]);
      const oldCount = match[2] === undefined ? 1 : Number(match[2]);
      const newStart = Number(match[3]);
      const newCount = match[4] === undefined ? 1 : Number(match[4]);
      oldLine = oldStart;
      newLine = newStart;
      current = {
        header: rawLine,
        oldStart,
        oldCount,
        newStart,
        newCount,
        lines: [{ kind: 'hunk', text: rawLine }],
        changedLines: 0,
      };
      hunks.push(current);
      continue;
    }

    if (!current) {
      continue;
    }

    if (rawLine.startsWith('diff --git ')) {
      current = null;
      continue;
    }

    if (rawLine.startsWith('+')) {
      current.lines.push({
        kind: 'add',
        newLine,
        text: rawLine.slice(1),
      });
      newLine += 1;
      current.changedLines += 1;
    } else if (rawLine.startsWith('-')) {
      current.lines.push({
        kind: 'del',
        oldLine,
        text: rawLine.slice(1),
      });
      oldLine += 1;
      current.changedLines += 1;
    } else if (rawLine.startsWith(' ')) {
      current.lines.push({
        kind: 'context',
        oldLine,
        newLine,
        text: rawLine.slice(1),
      });
      oldLine += 1;
      newLine += 1;
    }
  }

  return hunks;
}

function lineAnchor(line: IntentDiffLine): number | undefined {
  return line.newLine ?? line.oldLine;
}

/**
 * Slice real verbatim diff lines from parsed hunks around an optional line range.
 * Always returns lines verbatim from the real Git patch (never synthetic text).
 */
export function extractSliceLines(
  hunks: readonly ParsedHunk[],
  requestedStart?: number,
  requestedEnd?: number,
  maxLines = MAX_SLICE_LINES,
): {
  startLine: number;
  endLine: number;
  added: number;
  removed: number;
  lines: IntentDiffLine[];
} | null {
  if (hunks.length === 0) {
    return null;
  }

  const startReq =
    typeof requestedStart === 'number' &&
    Number.isFinite(requestedStart) &&
    requestedStart > 0
      ? Math.floor(requestedStart)
      : undefined;
  const endReq =
    typeof requestedEnd === 'number' &&
    Number.isFinite(requestedEnd) &&
    requestedEnd > 0
      ? Math.floor(requestedEnd)
      : startReq;

  // Choose the hunk that overlaps the requested range, else the nearest hunk, else the largest hunk.
  let chosen = hunks[0];
  if (startReq !== undefined) {
    const lo = Math.min(startReq, endReq ?? startReq);
    const hi = Math.max(startReq, endReq ?? startReq);
    let bestDistance = Number.POSITIVE_INFINITY;
    for (const hunk of hunks) {
      const hStart = hunk.newCount > 0 ? hunk.newStart : hunk.oldStart;
      const hEnd =
        hunk.newCount > 0
          ? hunk.newStart + Math.max(hunk.newCount - 1, 0)
          : hunk.oldStart + Math.max(hunk.oldCount - 1, 0);
      const distance =
        hi < hStart ? hStart - hi : lo > hEnd ? lo - hEnd : 0;
      if (distance < bestDistance) {
        bestDistance = distance;
        chosen = hunk;
      }
    }
  } else {
    chosen = hunks.reduce(
      (best, next) => (next.changedLines > best.changedLines ? next : best),
      hunks[0],
    );
  }

  const body = chosen.lines.filter((line) => line.kind !== 'hunk');
  if (body.length === 0) {
    return null;
  }

  let selected = body;
  if (startReq !== undefined) {
    const lo = Math.min(startReq, endReq ?? startReq);
    const hi = Math.max(startReq, endReq ?? startReq);
    const matchingIndexes: number[] = [];
    for (let i = 0; i < body.length; i += 1) {
      const num = lineAnchor(body[i]);
      if (num !== undefined && num >= lo && num <= hi) {
        matchingIndexes.push(i);
      }
    }
    if (matchingIndexes.length > 0) {
      const sliceFrom = Math.max(0, matchingIndexes[0] - 2);
      const sliceTo = Math.min(
        body.length,
        matchingIndexes[matchingIndexes.length - 1] + 3,
      );
      selected = body.slice(sliceFrom, sliceTo);
    }
  }

  if (selected.length > maxLines) {
    selected = selected.slice(0, maxLines);
  }

  const lines: IntentDiffLine[] = [
    { kind: 'hunk', text: chosen.header },
    ...selected,
  ];
  const anchors = selected
    .map(lineAnchor)
    .filter((value): value is number => value !== undefined);
  const startLine = anchors[0] ?? (chosen.newStart || chosen.oldStart || 1);
  const endLine = anchors[anchors.length - 1] ?? startLine;
  let added = 0;
  let removed = 0;
  for (const line of selected) {
    if (line.kind === 'add') added += 1;
    if (line.kind === 'del') removed += 1;
  }

  return { startLine, endLine, added, removed, lines };
}

function isMechanicalPath(filePath: string): string | null {
  const lower = filePath.toLowerCase();
  const base = lower.split('/').pop() ?? lower;
  if (
    base === 'package-lock.json' ||
    base === 'cargo.lock' ||
    base === 'pnpm-lock.yaml' ||
    base === 'yarn.lock' ||
    base === 'bun.lockb' ||
    base === 'bun.lock'
  ) {
    return 'Lockfile update';
  }
  if (
    lower.endsWith('.snap') ||
    lower.endsWith('.min.js') ||
    lower.endsWith('.min.css') ||
    lower.endsWith('.svg') ||
    lower.endsWith('.png') ||
    lower.endsWith('.jpg')
  ) {
    return 'Generated or asset file';
  }
  if (
    base.startsWith('.prettier') ||
    base.startsWith('.eslint') ||
    base === '.gitignore' ||
    base === '.editorconfig'
  ) {
    return 'Repository config';
  }
  return null;
}

function isTestPath(filePath: string): boolean {
  const lower = filePath.toLowerCase();
  return (
    lower.startsWith('tests/') ||
    lower.includes('/tests/') ||
    lower.includes('/__tests__/') ||
    lower.endsWith('.test.ts') ||
    lower.endsWith('.test.tsx') ||
    lower.endsWith('.spec.ts') ||
    lower.endsWith('_tests.rs') ||
    lower.endsWith('_test.rs')
  );
}

function computeCoverage(
  review: Review,
  chapters: readonly IntentChapter[],
  outsideIntent: readonly OutsideIntentItem[],
  mechanical: readonly IntentMechanicalFile[],
): IntentCoverage {
  const totalLines = review.files.reduce(
    (sum, file) => sum + file.added + file.removed,
    0,
  );
  const shownFileSet = new Set<string>();
  const shownLinesByFile = new Map<string, number>();

  for (const chapter of chapters) {
    for (const slice of chapter.slices) {
      shownFileSet.add(slice.path);
      shownLinesByFile.set(
        slice.path,
        (shownLinesByFile.get(slice.path) ?? 0) + slice.added + slice.removed,
      );
    }
  }
  for (const item of outsideIntent) {
    shownFileSet.add(item.path);
  }

  let shownLines = 0;
  for (const file of review.files) {
    const fileTotal = file.added + file.removed;
    const counted = shownLinesByFile.get(file.path) ?? 0;
    shownLines += Math.min(fileTotal, counted);
  }

  const mechanicalLines = mechanical.reduce(
    (sum, file) => sum + file.added + file.removed,
    0,
  );

  return {
    shownLines,
    totalLines,
    shownFiles: shownFileSet.size,
    totalFiles: review.files.length,
    mechanicalLines,
    mechanicalFiles: mechanical.length,
  };
}

/**
 * Deterministic fallback intent grouping built strictly from real patches.
 * Ensures Intent View works immediately even before a local AI agent runs.
 */
export function buildHeuristicIntent(
  review: Review,
  patches: readonly ReviewPatch[],
  digest: string,
  note?: string,
): ReviewIntent {
  const patchByPath = new Map(patches.map((patch) => [patch.path, patch]));
  const coreSlices: IntentSlice[] = [];
  const testSlices: IntentSlice[] = [];
  const mechanical: IntentMechanicalFile[] = [];

  const ranked = [...review.files].sort(
    (a, b) => b.added + b.removed - (a.added + a.removed),
  );

  for (const file of ranked) {
    const mechReason = isMechanicalPath(file.path);
    const patch = patchByPath.get(file.path);
    if (mechReason || !patch || patch.tooLarge || patch.error) {
      mechanical.push({
        path: file.path,
        reason:
          mechReason ??
          (patch?.tooLarge
            ? 'Large file omitted from inline intent'
            : 'No textual hunk available'),
        added: file.added,
        removed: file.removed,
      });
      continue;
    }

    const hunks = parsePatchHunks(patch.patch);
    const sliced = extractSliceLines(hunks);
    if (!sliced) {
      mechanical.push({
        path: file.path,
        reason: 'Metadata or binary change',
        added: file.added,
        removed: file.removed,
      });
      continue;
    }

    const isTest = isTestPath(file.path);
    const target = isTest ? testSlices : coreSlices;
    if (target.length >= (isTest ? 4 : 8)) {
      mechanical.push({
        path: file.path,
        reason: isTest
          ? 'Additional test file folded'
          : 'Secondary change folded for brevity',
        added: file.added,
        removed: file.removed,
      });
      continue;
    }

    target.push({
      id: `slice-${file.path}-${sliced.startLine}`,
      path: file.path,
      tier: isTest ? 'test' : target.length < 4 ? 'core' : 'supporting',
      rationale: isTest
        ? `Verifies behavior changes (+${file.added}/-${file.removed})`
        : `Primary changes in ${file.path} (+${file.added}/-${file.removed})`,
      startLine: sliced.startLine,
      endLine: sliced.endLine,
      added: sliced.added,
      removed: sliced.removed,
      lines: sliced.lines,
    });
  }

  const chapters: IntentChapter[] = [];
  if (coreSlices.length > 0) {
    chapters.push({
      id: 'chapter-core',
      title: review.pullRequest?.title || 'Primary implementation changes',
      summary: `Highlights the main source hunks across ${coreSlices.length} file${coreSlices.length === 1 ? '' : 's'}.`,
      slices: coreSlices,
    });
  }
  if (testSlices.length > 0) {
    chapters.push({
      id: 'chapter-tests',
      title: 'Verification & test coverage',
      summary: `Test updates across ${testSlices.length} file${testSlices.length === 1 ? '' : 's'}.`,
      slices: testSlices,
    });
  }

  const totalChanged = review.files.reduce(
    (sum, file) => sum + file.added + file.removed,
    0,
  );
  const summary = review.pullRequest?.title
    ? `${review.pullRequest.title} (${review.files.length} files, ${totalChanged} changed lines).`
    : `${review.files.length} changed files (${totalChanged} lines) grouped by primary hunks and mechanical fallout.`;

  return {
    version: 1,
    digest,
    generatedAt: new Date().toISOString(),
    source: 'heuristic',
    ...(note ? { note } : {}),
    summary,
    outsideIntent: [],
    chapters,
    mechanical,
    coverage: computeCoverage(review, chapters, [], mechanical),
  };
}

function buildIntentPrompt(
  review: Review,
  patches: readonly ReviewPatch[],
): string {
  const patchByPath = new Map(patches.map((patch) => [patch.path, patch]));
  const headerLines = [
    'You are preparing an Intent View for a human code reviewer in Sift.',
    'Identify the highest-signal behavioral changes, order them into 1 to 5 conceptual chapters, and flag anything outside the stated goal.',
    'Do NOT invent files or code. Reference exact file paths and 1-based line numbers from the patches below.',
    '',
    'Return ONLY a single JSON object matching this exact schema (no prose outside JSON):',
    '{',
    '  "summary": "1-2 sentence overview of what this change achieves",',
    '  "outsideIntent": [',
    '    { "title": "short title", "reason": "why it may be unexpected or risky", "risk": "low|medium|high", "path": "exact/path", "startLine": 12, "endLine": 20 }',
    '  ],',
    '  "chapters": [',
    '    {',
    '      "title": "short conceptual chapter title",',
    '      "summary": "1 sentence explaining the intent of this chapter",',
    '      "slices": [',
    '        { "path": "exact/path", "tier": "core|risk|supporting|test", "rationale": "1-line why this hunk matters", "startLine": 10, "endLine": 35 }',
    '      ]',
    '    }',
    '  ],',
    '  "mechanical": [',
    '    { "path": "exact/path", "reason": "why this file is mechanical/plumbing" }',
    '  ]',
    '}',
    '',
    `Repository: ${review.name}`,
    `Comparison: ${review.base} -> ${review.head} (${review.mode})`,
  ];

  if (review.pullRequest) {
    headerLines.push(
      `Pull Request #${review.pullRequest.number}: ${review.pullRequest.title}`,
    );
    if (review.pullRequest.body.trim()) {
      headerLines.push(
        `PR Description:\n${review.pullRequest.body.trim().slice(0, 2000)}`,
      );
    }
  } else if (review.headCommit?.subject) {
    headerLines.push(`Head Commit: ${review.headCommit.subject}`);
  }

  headerLines.push('', 'Changed files:');
  for (const file of review.files) {
    headerLines.push(
      `- ${file.status} ${file.path} (+${file.added}/-${file.removed})`,
    );
  }

  headerLines.push('', 'Unified diff patches:');
  let budget = MAX_PROMPT_PATCH_CHARS;
  for (const file of review.files) {
    const patch = patchByPath.get(file.path);
    if (!patch || !patch.patch || patch.tooLarge || patch.error) {
      continue;
    }
    if (isMechanicalPath(file.path)) {
      continue;
    }
    if (budget <= 0) {
      headerLines.push(
        `... (remaining patches omitted for prompt budget; classify omitted files as mechanical if appropriate)`,
      );
      break;
    }
    const chunk =
      patch.patch.length > budget
        ? `${patch.patch.slice(0, budget)}\n... (truncated)`
        : patch.patch;
    headerLines.push(chunk);
    budget -= chunk.length;
  }

  return headerLines.join('\n');
}

function asTier(value: unknown): IntentSliceTier {
  if (
    value === 'core' ||
    value === 'supporting' ||
    value === 'risk' ||
    value === 'test'
  ) {
    return value;
  }
  return 'supporting';
}

function asRisk(value: unknown): IntentRisk {
  if (value === 'high' || value === 'medium' || value === 'low') {
    return value;
  }
  return 'medium';
}

function nonEmptyString(value: unknown): string | null {
  return typeof value === 'string' && value.trim() ? value.trim() : null;
}

/**
 * Validate and hydrate an AI-generated manifest strictly against the real review patches.
 * Never allows fabricated paths or fabricated code lines into the final ReviewIntent.
 */
export function validateAgentIntent(
  raw: unknown,
  review: Review,
  patches: readonly ReviewPatch[],
  digest: string,
  meta: { provider: string; providerLabel: string },
): ReviewIntent {
  if (!raw || typeof raw !== 'object') {
    throw new Error('Intent manifest must be a JSON object.');
  }
  const obj = raw as Record<string, unknown>;
  const fileByPath = new Map(review.files.map((file) => [file.path, file]));
  const hunksByPath = new Map<string, ParsedHunk[]>();
  for (const patch of patches) {
    if (patch.patch && !patch.tooLarge && !patch.error) {
      hunksByPath.set(patch.path, parsePatchHunks(patch.patch));
    }
  }

  const coveredFiles = new Set<string>();
  const chapters: IntentChapter[] = [];
  const rawChapters = Array.isArray(obj.chapters) ? obj.chapters : [];

  for (let cIndex = 0; cIndex < rawChapters.length; cIndex += 1) {
    const rawChapter = rawChapters[cIndex];
    if (!rawChapter || typeof rawChapter !== 'object') continue;
    const ch = rawChapter as Record<string, unknown>;
    const title = nonEmptyString(ch.title) ?? `Chapter ${cIndex + 1}`;
    const summary = nonEmptyString(ch.summary) ?? '';
    const rawSlices = Array.isArray(ch.slices) ? ch.slices : [];
    const slices: IntentSlice[] = [];

    for (let sIndex = 0; sIndex < rawSlices.length; sIndex += 1) {
      const rawSlice = rawSlices[sIndex];
      if (!rawSlice || typeof rawSlice !== 'object') continue;
      const sl = rawSlice as Record<string, unknown>;
      const filePath = nonEmptyString(sl.path);
      if (!filePath || !fileByPath.has(filePath)) continue;
      const hunks = hunksByPath.get(filePath);
      if (!hunks || hunks.length === 0) continue;

      const sliced = extractSliceLines(
        hunks,
        typeof sl.startLine === 'number' ? sl.startLine : undefined,
        typeof sl.endLine === 'number' ? sl.endLine : undefined,
      );
      if (!sliced) continue;

      coveredFiles.add(filePath);
      slices.push({
        id: `c${cIndex}-s${sIndex}-${filePath}-${sliced.startLine}`,
        path: filePath,
        tier: asTier(sl.tier),
        rationale:
          nonEmptyString(sl.rationale) ?? `Key change in ${filePath}`,
        startLine: sliced.startLine,
        endLine: sliced.endLine,
        added: sliced.added,
        removed: sliced.removed,
        lines: sliced.lines,
      });
    }

    if (slices.length > 0) {
      chapters.push({
        id: `chapter-${cIndex + 1}`,
        title,
        summary,
        slices,
      });
    }
  }

  const outsideIntent: OutsideIntentItem[] = [];
  const rawOutside = Array.isArray(obj.outsideIntent) ? obj.outsideIntent : [];
  for (let i = 0; i < rawOutside.length; i += 1) {
    const item = rawOutside[i];
    if (!item || typeof item !== 'object') continue;
    const rec = item as Record<string, unknown>;
    const filePath = nonEmptyString(rec.path);
    const title = nonEmptyString(rec.title);
    const reason = nonEmptyString(rec.reason);
    if (!filePath || !fileByPath.has(filePath) || !title || !reason) continue;
    outsideIntent.push({
      id: `outside-${i + 1}`,
      title,
      reason,
      risk: asRisk(rec.risk),
      path: filePath,
      ...(typeof rec.startLine === 'number' && rec.startLine > 0
        ? { startLine: Math.floor(rec.startLine) }
        : {}),
      ...(typeof rec.endLine === 'number' && rec.endLine > 0
        ? { endLine: Math.floor(rec.endLine) }
        : {}),
    });
  }

  // Record explicit mechanical reasons from the agent, then fold any remaining uncovered files
  // so 100% of changed files and lines are accounted for.
  const mechanicalReasons = new Map<string, string>();
  const rawMechanical = Array.isArray(obj.mechanical) ? obj.mechanical : [];
  for (const item of rawMechanical) {
    if (!item || typeof item !== 'object') continue;
    const rec = item as Record<string, unknown>;
    const filePath = nonEmptyString(rec.path);
    const reason = nonEmptyString(rec.reason);
    if (filePath && fileByPath.has(filePath) && reason) {
      mechanicalReasons.set(filePath, reason);
    }
  }

  const mechanical: IntentMechanicalFile[] = [];
  for (const file of review.files) {
    if (coveredFiles.has(file.path)) continue;
    mechanical.push({
      path: file.path,
      reason:
        mechanicalReasons.get(file.path) ??
        isMechanicalPath(file.path) ??
        'Folded outside primary intent slices',
      added: file.added,
      removed: file.removed,
    });
  }

  if (chapters.length === 0 && review.files.length > 0) {
    throw new Error(
      'Agent intent did not reference any valid changed hunks in this review.',
    );
  }

  const summary =
    nonEmptyString(obj.summary) ??
    review.pullRequest?.title ??
    `Intent breakdown across ${review.files.length} changed files.`;

  return {
    version: 1,
    digest,
    generatedAt: new Date().toISOString(),
    source: 'agent',
    provider: meta.provider,
    providerLabel: meta.providerLabel,
    summary,
    outsideIntent,
    chapters,
    mechanical,
    coverage: computeCoverage(review, chapters, outsideIntent, mechanical),
  };
}

export async function generateReviewIntent(
  review: Review,
  patches: readonly ReviewPatch[],
  options: {
    mode?: AnalysisMode;
    refresh?: boolean;
    provider?: Provider;
    runPrompt?: AgentPromptRunner;
    useCache?: boolean;
  } = {},
): Promise<ReviewIntent | null> {
  const digest = reviewDigest(review, patches);
  const cacheFile = `intent-${review.scopeKey}.json`;
  const useCache = options.useCache !== false;
  const mode = options.mode ?? 'agent';

  if (useCache && !options.refresh) {
    const cached = await readAnalysisCache<ReviewIntent>(
      review.repo,
      cacheFile,
      digest,
    );
    if (cached) {
      return cached;
    }
  }

  if (mode === 'cache') {
    return null;
  }

  if (review.files.length === 0) {
    return {
      version: 1,
      digest,
      generatedAt: new Date().toISOString(),
      source: 'heuristic',
      summary: 'No changes to analyze in this comparison.',
      outsideIntent: [],
      chapters: [],
      mechanical: [],
      coverage: {
        shownLines: 0,
        totalLines: 0,
        shownFiles: 0,
        totalFiles: 0,
        mechanicalLines: 0,
        mechanicalFiles: 0,
      },
    };
  }

  if (mode === 'heuristic') {
    const heuristic = buildHeuristicIntent(review, patches, digest);
    if (useCache) {
      await writeAnalysisCache(review.repo, cacheFile, heuristic);
    }
    return heuristic;
  }

  const runPrompt = options.runPrompt ?? runReadOnlyAgentPrompt;
  try {
    const prompt = buildIntentPrompt(review, patches);
    const response = await runPrompt({
      repo: review.repo,
      prompt,
      provider: options.provider,
    });
    const parsed = extractJsonObject(response.text);
    const intent = validateAgentIntent(parsed, review, patches, digest, {
      provider: response.provider,
      providerLabel: response.providerLabel,
    });
    if (useCache) {
      await writeAnalysisCache(review.repo, cacheFile, intent);
    }
    return intent;
  } catch (error) {
    const reason =
      error instanceof Error ? error.message : 'Local agent unavailable.';
    const fallback = buildHeuristicIntent(
      review,
      patches,
      digest,
      `Showing structural grouping (${reason})`,
    );
    if (useCache) {
      await writeAnalysisCache(review.repo, cacheFile, fallback);
    }
    return fallback;
  }
}
