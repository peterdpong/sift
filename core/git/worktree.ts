import { lstat } from 'node:fs/promises';
import path from 'node:path';
import { runGitText } from './command';
import { readCheckout } from './refs';
import type { Checkout } from './types';
import { listUntrackedFiles } from './untracked';
import { hash, mapLimit } from './util';

export type WorkingTreeState = Checkout & {
  revision: string;
};

export type TrackedStatusEntry = {
  path: string;
  staged: boolean;
  unstaged: boolean;
};

export type WorkingTreeStatus = {
  /** Raw `git status --porcelain=v1 -z --untracked-files=no` output. */
  rawStatus: string;
  /** Unique paths with staged (index vs. HEAD) changes. */
  staged: Set<string>;
  /** Unique paths with unstaged (working tree vs. index) changes. */
  unstaged: Set<string>;
  /** Unique non-ignored untracked paths not already listed in tracked status. */
  untracked: Set<string>;
  /** Union of all changed tracked and untracked paths. */
  changed: Set<string>;
};

/** Read NUL-delimited `git status --porcelain=v1` records for tracked files. */
export function readPorcelainStatus(repo: string): Promise<string> {
  return runGitText(repo, [
    'status',
    '--porcelain=v1',
    '-z',
    '--untracked-files=no',
  ]);
}

/**
 * Parse `git status --porcelain=v1 -z` output (`XY path\0`).
 * X is the index (staged) status and Y is the working-tree (unstaged) status.
 * Renames (R) and copies (C) emit the original path in the following record.
 */
export function parsePorcelainStatus(output: string): TrackedStatusEntry[] {
  const entries: TrackedStatusEntry[] = [];
  let skipOriginalPath = false;

  for (const record of output.split('\0')) {
    if (skipOriginalPath) {
      skipOriginalPath = false;
      continue;
    }

    // Ignore the empty record after the final NUL.
    if (!record) {
      continue;
    }

    const indexStatus = record[0];
    const workTreeStatus = record[1];
    entries.push({
      path: record.slice(3), // Strip "XY " to keep the current path.
      staged: indexStatus !== ' ' && indexStatus !== '?',
      unstaged: workTreeStatus !== ' ' && workTreeStatus !== '?',
    });

    // Renames (R) and copies (C) include the original path in the next record.
    skipOriginalPath = /[RC]/.test(record.slice(0, 2));
  }

  return entries;
}

/**
 * Read both tracked porcelain status and committable untracked files in parallel,
 * returning categorized sets of changed paths alongside the raw status output.
 */
export async function readWorkingTreeStatus(
  repo: string,
): Promise<WorkingTreeStatus> {
  const [rawStatus, untrackedList] = await Promise.all([
    readPorcelainStatus(repo),
    // Match the review's committable untracked files.
    listUntrackedFiles(repo),
  ]);

  const staged = new Set<string>();
  const unstaged = new Set<string>();
  const changed = new Set<string>();

  for (const entry of parsePorcelainStatus(rawStatus)) {
    if (entry.staged) {
      staged.add(entry.path);
    }
    if (entry.unstaged) {
      unstaged.add(entry.path);
    }
    changed.add(entry.path);
  }

  const untracked = new Set<string>();
  for (const file of untrackedList) {
    if (!changed.has(file)) {
      changed.add(file);
      untracked.add(file);
    }
  }

  return { rawStatus, staged, unstaged, untracked, changed };
}

export async function workingTrees(
  repos: string[],
  activeRepo?: string,
): Promise<(WorkingTreeState | null)[]> {
  if (!Array.isArray(repos) || repos.some((repo) => typeof repo !== 'string')) {
    throw new Error('Pass a list of repository folders.');
  }

  // Check and updated all open repositories.
  return mapLimit(repos, 4, async (repo) => {
    try {
      // Track branch switches and new commits in every repository.
      const { branch, sha } = await readCheckout(repo);

      let fingerprint = '';
      // Only inspect local file changes for the active repository.
      if (repo === activeRepo) {
        const [treeStatus, refs] = await Promise.all([
          readWorkingTreeStatus(repo),

          // Detect changes to branch tips used in the comparison.
          runGitText(repo, [
            'for-each-ref',
            '--format=%(refname)%00%(objectname)',
            'refs/heads',
            'refs/remotes',
          ]),
        ]);

        // Keep path order stable so fingerprint stays stable.
        const fileMetadata = await mapLimit(
          [...treeStatus.changed].sort(),
          16,
          async (name) => {
            try {
              // Read metadata for the file itself, without following symlinks.
              const stat = await lstat(path.join(repo, name), { bigint: true });
              return [
                name,
                stat.size,
                stat.mtimeNs,
                stat.ctimeNs,
                stat.mode,
                stat.ino,
              ].map(String);
            } catch (error: any) {
              if (error.code === 'ENOENT' || error.code === 'ENOTDIR') {
                return [name, 'missing'];
              }

              throw error;
            }
          },
        );

        // Status alone misses repeated edits to an already modified/untracked file.
        fingerprint = JSON.stringify([
          treeStatus.rawStatus,
          refs,
          fileMetadata,
        ]);
      }

      return {
        repo,
        branch,
        sha,
        // Local-state fingerprint used to decide whether the review needs refreshing.
        revision: hash(JSON.stringify([branch, sha, fingerprint])),
      };
    } catch {
      // Don't block other repos from updating on error.
      return null;
    }
  });
}
