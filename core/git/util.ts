import { createHash } from 'node:crypto';

/**
 * Produce a stable SHA-256 hex.
 */
export const hash = (value: string | Buffer) =>
  createHash('sha256').update(value).digest('hex');

/** Parse a JSON payload and narrow it with `guard`, returning `undefined` on mismatch. */
export function parseJson<T>(
  text: string,
  guard: (value: unknown) => value is T,
): T | undefined {
  const parsed: unknown = JSON.parse(text);
  return guard(parsed) ? parsed : undefined;
}

/** Parse a JSON array payload and keep elements matching `guard`. */
export function parseJsonArray<T>(
  text: string,
  guard: (value: unknown) => value is T,
): T[] {
  const parsed: unknown = JSON.parse(text);
  return Array.isArray(parsed) ? parsed.filter(guard) : [];
}

/**
 * Map items with at most `limit` calls in flight, preserving input order.
 */
export async function mapLimit<T, R>(
  items: readonly T[],
  limit: number,
  fn: (item: T, index: number) => Promise<R>,
): Promise<R[]> {
  const results = new Array<R>(items.length);
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const index = next++;
      results[index] = await fn(items[index], index);
    }
  };
  await Promise.all(
    Array.from({ length: Math.min(limit, items.length) }, worker),
  );
  return results;
}
