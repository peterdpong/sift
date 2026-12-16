import { readdir, readFile, stat, unlink } from 'node:fs/promises';
import path from 'node:path';
import { runGitText as git } from './git';
import { resolveReviewStateDir, type ReviewStateMeta } from './review-state';

/** Age after which legacy/untracked review state files are considered stale. */
export const DEFAULT_STALE_AFTER_MS = 30 * 24 * 60 * 60 * 1000;

const FULL_SHA = /^[0-9a-f]{40}$/i;
const PR_URL_PATTERN = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/pull\/(\d+)$/;

export type RepoStorageSummary = {
  repo: string;
  name: string;
  storageDir: string;
  totalBytes: number;
  reviewCount: number;
  viewedFiles: number;
  commentCount: number;
  threadCount: number;
  prCacheCount: number;
  corruptCount: number;
  staleCount: number;
  staleBytes: number;
  error?: string;
};

export type StorageCleanupResult = {
  removedFiles: number;
  removedBytes: number;
  removedRefs: number;
};

export type PruneOptions = {
  /** Override current time (ms since epoch) for testing. */
  now?: number;
  /** Override TTL for legacy files without metadata or detached commits. */
  staleAfterMs?: number;
  /** URL of a pull request that was just merged or closed. */
  mergedPrUrl?: string;
  /** Head branch name of a pull request that was just merged or closed. */
  mergedBranch?: string;
};

type RepoRefs = {
  full: Set<string>;
  short: Set<string>;
};

type StoredEntry = {
  name: string;
  fullPath: string;
  bytes: number;
  kind: 'review' | 'pr' | 'corrupt';
  stale: boolean;
  viewedFiles: number;
  commentCount: number;
  threadCount: number;
  prNamespace?: string;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function parseMeta(value: unknown): ReviewStateMeta | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  if (
    typeof value.head !== 'string' ||
    typeof value.base !== 'string' ||
    (value.mode !== 'branch' && value.mode !== 'working') ||
    typeof value.updatedAt !== 'string'
  ) {
    return undefined;
  }
  return {
    head: value.head,
    base: value.base,
    mode: value.mode,
    updatedAt: value.updatedAt,
    ...(typeof value.prUrl === 'string' ? { prUrl: value.prUrl } : {}),
  };
}

function prNamespaceFromUrl(url: unknown): string | undefined {
  if (typeof url !== 'string') {
    return undefined;
  }
  const match = PR_URL_PATTERN.exec(url);
  return match ? `refs/sift/${match[1]}/${match[2]}` : undefined;
}

async function readRepoRefs(repo: string): Promise<RepoRefs> {
  const output = await git(repo, [
    'for-each-ref',
    '--format=%(refname)\t%(refname:short)',
  ]);
  const full = new Set<string>();
  const short = new Set<string>();
  for (const line of output.split('\n')) {
    if (!line) {
      continue;
    }
    const [refname, shortname] = line.split('\t');
    if (refname) {
      full.add(refname);
    }
    if (shortname) {
      short.add(shortname);
    }
  }
  return { full, short };
}

function headRefExists(head: string, refs: RepoRefs): boolean | 'unknown' {
  if (!head || head === 'HEAD') {
    return true;
  }
  if (FULL_SHA.test(head)) {
    return 'unknown';
  }
  if (head.startsWith('refs/')) {
    return refs.full.has(head);
  }
  return (
    refs.full.has(`refs/heads/${head}`) ||
    refs.full.has(`refs/remotes/${head}`) ||
    refs.short.has(head)
  );
}

function matchesMergedBranch(head: string, mergedBranch?: string): boolean {
  if (!mergedBranch) {
    return false;
  }
  return (
    head === mergedBranch ||
    head === `refs/heads/${mergedBranch}` ||
    head === `origin/${mergedBranch}` ||
    head === `refs/remotes/origin/${mergedBranch}`
  );
}

function isManagedFile(name: string): boolean {
  return name.endsWith('.json') || name.includes('.corrupt-');
}

async function scanStorageDir(
  repo: string,
  storageDir: string,
  options: PruneOptions = {},
): Promise<{ entries: StoredEntry[]; refs: RepoRefs }> {
  let names: string[];
  try {
    names = (await readdir(storageDir)).filter(isManagedFile);
  } catch (error: any) {
    if (error?.code === 'ENOENT') {
      return { entries: [], refs: { full: new Set(), short: new Set() } };
    }
    throw error;
  }

  if (names.length === 0) {
    return { entries: [], refs: { full: new Set(), short: new Set() } };
  }

  const now = options.now ?? Date.now();
  const staleAfterMs = options.staleAfterMs ?? DEFAULT_STALE_AFTER_MS;
  const refs = await readRepoRefs(repo);

  const fileInfos = await Promise.all(
    names.map(async (name) => {
      const fullPath = path.join(storageDir, name);
      try {
        const info = await stat(fullPath);
        if (!info.isFile()) {
          return undefined;
        }
        return { name, fullPath, bytes: info.size, mtimeMs: info.mtimeMs };
      } catch {
        return undefined;
      }
    }),
  );

  const validFiles = fileInfos.filter(
    (entry): entry is NonNullable<typeof entry> => entry !== undefined,
  );

  // First pass: inspect PR metadata caches so review states referencing
  // closed/merged imported PRs are also marked stale.
  const closedPrHeadRefs = new Set<string>();
  const closedPrUrls = new Set<string>();
  const entries: StoredEntry[] = [];

  for (const file of validFiles) {
    if (file.name.includes('.corrupt-')) {
      entries.push({
        name: file.name,
        fullPath: file.fullPath,
        bytes: file.bytes,
        kind: 'corrupt',
        stale: true,
        viewedFiles: 0,
        commentCount: 0,
        threadCount: 0,
      });
      continue;
    }

    if (!file.name.startsWith('pr-')) {
      continue;
    }

    let parsed: unknown;
    try {
      parsed = JSON.parse(await readFile(file.fullPath, 'utf8'));
    } catch {
      entries.push({
        name: file.name,
        fullPath: file.fullPath,
        bytes: file.bytes,
        kind: 'pr',
        stale: true,
        viewedFiles: 0,
        commentCount: 0,
        threadCount: 0,
      });
      continue;
    }

    const record = isRecord(parsed) ? parsed : {};
    const state =
      typeof record.state === 'string' ? record.state.toUpperCase() : '';
    const url = typeof record.url === 'string' ? record.url : undefined;
    const prNamespace = prNamespaceFromUrl(url);
    const prHeadRef = prNamespace ? `${prNamespace}/head` : undefined;
    const isClosedOrMerged =
      state === 'MERGED' ||
      state === 'CLOSED' ||
      (Boolean(options.mergedPrUrl) && url === options.mergedPrUrl);
    const refMissing = prHeadRef ? !refs.full.has(prHeadRef) : false;

    if (isClosedOrMerged) {
      if (prHeadRef) {
        closedPrHeadRefs.add(prHeadRef);
      }
      if (url) {
        closedPrUrls.add(url);
      }
    }

    entries.push({
      name: file.name,
      fullPath: file.fullPath,
      bytes: file.bytes,
      kind: 'pr',
      stale: isClosedOrMerged || refMissing,
      viewedFiles: 0,
      commentCount: 0,
      threadCount: 0,
      ...(prNamespace ? { prNamespace } : {}),
    });
  }

  // Second pass: inspect per-review state files (`<scopeKey>.json`).
  for (const file of validFiles) {
    if (file.name.includes('.corrupt-') || file.name.startsWith('pr-')) {
      continue;
    }

    let parsed: unknown;
    try {
      parsed = JSON.parse(await readFile(file.fullPath, 'utf8'));
    } catch {
      entries.push({
        name: file.name,
        fullPath: file.fullPath,
        bytes: file.bytes,
        kind: 'review',
        stale: true,
        viewedFiles: 0,
        commentCount: 0,
        threadCount: 0,
      });
      continue;
    }

    const record = isRecord(parsed) ? parsed : {};
    const viewedFiles = isRecord(record.viewed)
      ? Object.keys(record.viewed).length
      : 0;
    const commentCount = Array.isArray(record.comments)
      ? record.comments.length
      : 0;
    const threadCount = Array.isArray(record.threads)
      ? record.threads.length
      : 0;
    const sessionCount = isRecord(record.sessions)
      ? Object.keys(record.sessions).length
      : 0;
    const isEmpty =
      viewedFiles === 0 &&
      commentCount === 0 &&
      threadCount === 0 &&
      sessionCount === 0;

    const meta = parseMeta(record.meta);
    let stale = isEmpty;

    if (!stale && meta) {
      if (
        (options.mergedPrUrl && meta.prUrl === options.mergedPrUrl) ||
        (meta.prUrl && closedPrUrls.has(meta.prUrl)) ||
        closedPrHeadRefs.has(meta.head) ||
        matchesMergedBranch(meta.head, options.mergedBranch)
      ) {
        stale = true;
      } else {
        const exists = headRefExists(meta.head, refs);
        if (exists === false) {
          stale = true;
        } else if (exists === 'unknown') {
          const updatedAtMs = Date.parse(meta.updatedAt);
          const referenceTime = Number.isFinite(updatedAtMs)
            ? updatedAtMs
            : file.mtimeMs;
          stale = now - referenceTime > staleAfterMs;
        }
      }
    } else if (!stale) {
      // Legacy file written before metadata tracking: prune only after TTL.
      stale = now - file.mtimeMs > staleAfterMs;
    }

    entries.push({
      name: file.name,
      fullPath: file.fullPath,
      bytes: file.bytes,
      kind: 'review',
      stale,
      viewedFiles,
      commentCount,
      threadCount,
    });
  }

  return { entries, refs };
}

function summarize(
  repo: string,
  storageDir: string,
  entries: StoredEntry[],
): RepoStorageSummary {
  let totalBytes = 0;
  let reviewCount = 0;
  let viewedFiles = 0;
  let commentCount = 0;
  let threadCount = 0;
  let prCacheCount = 0;
  let corruptCount = 0;
  let staleCount = 0;
  let staleBytes = 0;

  for (const entry of entries) {
    totalBytes += entry.bytes;
    if (entry.kind === 'review') {
      reviewCount++;
      viewedFiles += entry.viewedFiles;
      commentCount += entry.commentCount;
      threadCount += entry.threadCount;
    } else if (entry.kind === 'pr') {
      prCacheCount++;
    } else if (entry.kind === 'corrupt') {
      corruptCount++;
    }
    if (entry.stale) {
      staleCount++;
      staleBytes += entry.bytes;
    }
  }

  return {
    repo,
    name: path.basename(repo) || repo,
    storageDir,
    totalBytes,
    reviewCount,
    viewedFiles,
    commentCount,
    threadCount,
    prCacheCount,
    corruptCount,
    staleCount,
    staleBytes,
  };
}

/** Inspect Sift's stored metadata under `<git-dir>/sift` for one repository. */
export async function inspectRepoStorage(
  repo: string,
  options: PruneOptions = {},
): Promise<RepoStorageSummary> {
  try {
    const storageDir = await resolveReviewStateDir(repo);
    const { entries } = await scanStorageDir(repo, storageDir, options);
    return summarize(repo, storageDir, entries);
  } catch (error: any) {
    return {
      repo,
      name: path.basename(repo) || repo,
      storageDir: '',
      totalBytes: 0,
      reviewCount: 0,
      viewedFiles: 0,
      commentCount: 0,
      threadCount: 0,
      prCacheCount: 0,
      corruptCount: 0,
      staleCount: 0,
      staleBytes: 0,
      error: error?.message || 'Could not inspect repository storage.',
    };
  }
}

/** Inspect Sift's stored metadata across multiple repositories. */
export async function inspectReposStorage(
  repos: string[],
  options: PruneOptions = {},
): Promise<RepoStorageSummary[]> {
  return Promise.all(repos.map((repo) => inspectRepoStorage(repo, options)));
}

async function deleteRefIfPresent(
  repo: string,
  ref: string,
  refs: RepoRefs,
): Promise<boolean> {
  if (!refs.full.has(ref)) {
    return false;
  }
  try {
    await git(repo, ['update-ref', '-d', ref]);
    refs.full.delete(ref);
    return true;
  } catch {
    return false;
  }
}

/** Remove stale review state, closed/merged PR caches, corrupt backups, and their PR refs. */
export async function pruneRepoStorage(
  repo: string,
  options: PruneOptions = {},
): Promise<StorageCleanupResult> {
  const storageDir = await resolveReviewStateDir(repo);
  const { entries, refs } = await scanStorageDir(repo, storageDir, options);
  let removedFiles = 0;
  let removedBytes = 0;
  let removedRefs = 0;

  for (const entry of entries) {
    if (!entry.stale) {
      continue;
    }
    try {
      await unlink(entry.fullPath);
      removedFiles++;
      removedBytes += entry.bytes;
    } catch (error: any) {
      if (error?.code !== 'ENOENT') {
        throw error;
      }
    }

    if (entry.prNamespace) {
      for (const suffix of ['head', 'base']) {
        if (
          await deleteRefIfPresent(repo, `${entry.prNamespace}/${suffix}`, refs)
        ) {
          removedRefs++;
        }
      }
    }
  }

  return { removedFiles, removedBytes, removedRefs };
}

/** Remove all Sift metadata files under `<git-dir>/sift` for one repository. */
export async function clearRepoStorage(
  repo: string,
): Promise<StorageCleanupResult> {
  const storageDir = await resolveReviewStateDir(repo);
  const { entries, refs } = await scanStorageDir(repo, storageDir);
  let removedFiles = 0;
  let removedBytes = 0;
  let removedRefs = 0;

  for (const entry of entries) {
    try {
      await unlink(entry.fullPath);
      removedFiles++;
      removedBytes += entry.bytes;
    } catch (error: any) {
      if (error?.code !== 'ENOENT') {
        throw error;
      }
    }

    // Only delete imported PR refs for closed/merged PRs so open PR tabs stay valid.
    if (entry.stale && entry.prNamespace) {
      for (const suffix of ['head', 'base']) {
        if (
          await deleteRefIfPresent(repo, `${entry.prNamespace}/${suffix}`, refs)
        ) {
          removedRefs++;
        }
      }
    }
  }

  return { removedFiles, removedBytes, removedRefs };
}
