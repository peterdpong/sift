import { access } from 'node:fs/promises';
import { constants } from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';
import type { ProviderAdapter } from './types';

export type ExecutableSpec = Pick<
  ProviderAdapter<string>,
  'id' | 'label' | 'binaries' | 'extraSearchDirs' | 'installHint'
>;

export type ExecutableLookup = Pick<
  ExecutableSpec,
  'id' | 'binaries' | 'extraSearchDirs'
>;

export async function findExecutable(
  spec: ExecutableLookup,
): Promise<string | undefined> {
  const envKey = spec.id.toUpperCase();
  const override = process.env[`SIFT_${envKey}_PATH`];
  const dirs = [
    ...(process.env.PATH || '').split(path.delimiter),
    path.join(homedir(), '.local/bin'),
    '/opt/homebrew/bin',
    '/usr/local/bin',
    ...(spec.extraSearchDirs || []),
  ].filter(Boolean);
  const seen = new Set<string>();
  const uniqueDirs = dirs.filter((dir) => {
    if (seen.has(dir)) {
      return false;
    }
    seen.add(dir);
    return true;
  });
  const candidates = override
    ? [override]
    : uniqueDirs.flatMap((dir) =>
        spec.binaries.map((binary) => path.join(dir, binary)),
      );
  for (const candidate of candidates) {
    try {
      await access(candidate, constants.X_OK);
      return path.resolve(candidate);
    } catch {
      /* try next */
    }
  }
  return undefined;
}

export async function resolveExecutable(spec: ExecutableSpec) {
  const resolved = await findExecutable(spec);
  if (resolved) {
    return resolved;
  }
  const envKey = spec.id.toUpperCase();
  throw new Error(
    `${spec.label} was not found. ${spec.installHint}, then restart Sift, or set SIFT_${envKey}_PATH.`,
  );
}
