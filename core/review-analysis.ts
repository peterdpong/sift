import path from 'node:path';
import type { Provider, ProviderInfo, Review, ReviewPatch } from './types';
import { executable, providerAdapter, providers } from './agents';
import { hash } from './git/util';
import { readJson, serialize, writeJson } from './json-file';
import { reviewStateDir } from './review-state';

const DEFAULT_ANALYSIS_TIMEOUT_MS = 90_000;

export type AnalysisMode = 'cache' | 'agent' | 'heuristic';

export type AgentPromptRunner = (input: {
  repo: string;
  prompt: string;
  provider?: Provider;
  timeoutMs?: number;
}) => Promise<{ text: string; provider: string; providerLabel: string }>;

/**
 * Deterministic fingerprint covering every changed file and patch digest in a review.
 * Used to cache AI review views and invalidate automatically when the diff changes.
 */
export function reviewDigest(
  review: Review,
  patches: readonly ReviewPatch[],
): string {
  const patchByPath = new Map(patches.map((patch) => [patch.path, patch]));
  const parts = [
    review.scopeKey,
    review.headSha,
    review.mergeBase,
    review.pullRequest?.title ?? '',
    ...review.files
      .map((file) => {
        const patch = patchByPath.get(file.path);
        return [
          file.path,
          file.status,
          String(file.added),
          String(file.removed),
          patch?.digest ?? '',
          patch?.tooLarge ? '1' : '0',
        ].join('\0');
      })
      .sort(),
  ];
  return hash(parts.join('\n'));
}

/**
 * Extract a JSON object from an agent response that may include markdown fences
 * or brief surrounding prose.
 */
export function extractJsonObject(text: string): unknown {
  const trimmed = text.trim();
  if (!trimmed) {
    throw new Error('The agent returned an empty response.');
  }

  const fenced = trimmed.match(/```(?:json)?\s*([\s\S]*?)```/i);
  const candidate = fenced ? fenced[1].trim() : trimmed;
  try {
    return JSON.parse(candidate);
  } catch {
    // Fall back to scanning for the outermost balanced JSON object.
  }

  const start = candidate.indexOf('{');
  if (start === -1) {
    throw new Error('The agent response did not contain a JSON object.');
  }
  let depth = 0;
  let inString = false;
  let escaped = false;
  for (let i = start; i < candidate.length; i += 1) {
    const ch = candidate[i];
    if (inString) {
      if (escaped) {
        escaped = false;
      } else if (ch === '\\') {
        escaped = true;
      } else if (ch === '"') {
        inString = false;
      }
      continue;
    }
    if (ch === '"') {
      inString = true;
    } else if (ch === '{') {
      depth += 1;
    } else if (ch === '}') {
      depth -= 1;
      if (depth === 0) {
        return JSON.parse(candidate.slice(start, i + 1));
      }
    }
  }

  throw new Error('The agent response contained an incomplete JSON object.');
}

async function pickProvider(preferred?: Provider): Promise<ProviderInfo> {
  const available = await providers();
  if (preferred) {
    const match = available.find((item) => item.id === preferred);
    if (!match) {
      throw new Error(`Unknown agent provider "${preferred}".`);
    }
    if (!match.available) {
      throw new Error(`${match.label} is not available. ${match.installHint}`);
    }
    return match;
  }
  const first = available.find((item) => item.available);
  if (!first) {
    const hints = available.map((item) => item.installHint).join(' ');
    throw new Error(
      hints || 'No local coding agent CLI is installed on PATH.',
    );
  }
  return first;
}

/**
 * Run a single read-only analysis prompt against an installed local agent provider.
 * All tool approvals are denied automatically; the agent only observes and answers.
 */
export const runReadOnlyAgentPrompt: AgentPromptRunner = async ({
  repo,
  prompt,
  provider: preferred,
  timeoutMs = DEFAULT_ANALYSIS_TIMEOUT_MS,
}) => {
  const info = await pickProvider(preferred);
  const adapter = providerAdapter(info.id);
  const bin = await executable(info.id);
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  let lastMessage = '';
  let lastError = '';

  try {
    await adapter.run({
      executable: bin,
      cwd: repo,
      mode: 'ask',
      prompt,
      signal: controller.signal,
      emit(event) {
        if (event.kind === 'message') {
          lastMessage = event.text;
        } else if (event.kind === 'error') {
          lastError = event.text;
        }
      },
      async saveSession() {},
      async approve() {
        return false;
      },
    });
  } catch (error) {
    if (controller.signal.aborted) {
      throw new Error(
        `${info.label} timed out after ${Math.round(timeoutMs / 1000)}s.`,
      );
    }
    throw error;
  } finally {
    clearTimeout(timer);
  }

  if (!lastMessage.trim() && lastError) {
    throw new Error(lastError);
  }

  return {
    text: lastMessage,
    provider: info.id,
    providerLabel: info.label,
  };
};

async function analysisCachePath(repo: string, filename: string) {
  return path.join(await reviewStateDir(repo), filename);
}

export async function readAnalysisCache<T extends { digest: string }>(
  repo: string,
  filename: string,
  expectedDigest: string,
): Promise<T | null> {
  const file = await analysisCachePath(repo, filename);
  const cached = await readJson<T | null>(file, () => null);
  if (!cached || cached.digest !== expectedDigest) {
    return null;
  }
  return cached;
}

export async function writeAnalysisCache<T extends { digest: string }>(
  repo: string,
  filename: string,
  value: T,
): Promise<void> {
  const file = await analysisCachePath(repo, filename);
  await serialize(`analysis\0${file}`, async () => {
    await writeJson(file, value as never);
  });
}
