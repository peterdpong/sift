import { test, type TestContext } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, mkdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { inspect, reviewPatches, runGitText as git } from '../core/git';
import {
  extractSliceLines,
  generateReviewIntent,
  parsePatchHunks,
  validateAgentIntent,
} from '../core/intent';
import { extractJsonObject, reviewDigest } from '../core/review-analysis';
import { HostService } from '../core/host';

async function fixture(t: TestContext) {
  const repo = await mkdtemp(path.join(tmpdir(), 'sift-intent-'));
  t.after(() => rm(repo, { recursive: true, force: true }));
  await git(repo, ['init', '-b', 'main']);
  await git(repo, ['config', 'user.name', 'Review Test']);
  await git(repo, ['config', 'user.email', 'review@example.invalid']);

  await mkdir(path.join(repo, 'src'), { recursive: true });
  await mkdir(path.join(repo, 'tests'), { recursive: true });
  await writeFile(
    path.join(repo, 'src/auth.ts'),
    [
      'export function canWrite(target: string, root: string): boolean {',
      '  return target.startsWith(root);',
      '}',
      '',
    ].join('\n'),
  );
  await writeFile(
    path.join(repo, 'package-lock.json'),
    '{"name":"demo","lockfileVersion":3}\n',
  );
  await git(repo, ['add', '.']);
  await git(repo, ['commit', '-m', 'Initial commit']);

  await git(repo, ['switch', '-c', 'feature']);
  await writeFile(
    path.join(repo, 'src/auth.ts'),
    [
      'import path from "node:path";',
      '',
      'export function canWrite(target: string, root: string): boolean {',
      '  const resolved = path.resolve(target);',
      '  if (resolved.includes(".git")) return false;',
      '  return resolved.startsWith(path.resolve(root));',
      '}',
      '',
    ].join('\n'),
  );
  await writeFile(
    path.join(repo, 'tests/auth.test.ts'),
    [
      'import { canWrite } from "../src/auth";',
      'export const ok = canWrite("/repo/a.ts", "/repo");',
      '',
    ].join('\n'),
  );
  await writeFile(
    path.join(repo, 'package-lock.json'),
    '{"name":"demo","lockfileVersion":3,"packages":{"":{}}}\n',
  );
  await git(repo, ['add', '.']);
  await git(repo, ['commit', '-m', 'Harden write path boundary']);

  const review = await inspect({ repo, base: 'main', head: 'feature' });
  const patches = await reviewPatches(review);
  return { repo, review, patches };
}

test('parsePatchHunks and extractSliceLines preserve exact line numbers and verbatim text', () => {
  const patch = [
    'diff --git a/src/a.ts b/src/a.ts',
    '--- a/src/a.ts',
    '+++ b/src/a.ts',
    '@@ -1,3 +1,5 @@ export function demo() {',
    ' const a = 1;',
    '-const b = 2;',
    '+const b = 3;',
    '+const c = 4;',
    ' return a + b;',
    '',
  ].join('\n');

  const hunks = parsePatchHunks(patch);
  assert.equal(hunks.length, 1);
  assert.equal(hunks[0].changedLines, 3);

  const slice = extractSliceLines(hunks, 2, 3);
  assert.ok(slice);
  assert.equal(slice.added, 2);
  assert.equal(slice.removed, 1);
  assert.equal(slice.lines[0].kind, 'hunk');
  assert.ok(slice.lines.some((l) => l.kind === 'add' && l.newLine === 2 && l.text === 'const b = 3;'));
  assert.ok(slice.lines.some((l) => l.kind === 'del' && l.oldLine === 2 && l.text === 'const b = 2;'));
});

test('extractJsonObject parses raw, fenced, and prose-wrapped JSON objects', () => {
  assert.deepEqual(extractJsonObject('{"ok":true}'), { ok: true });
  assert.deepEqual(extractJsonObject('Here you go:\n```json\n{"a":1}\n```'), {
    a: 1,
  });
  assert.deepEqual(
    extractJsonObject('Result: {"nested":{"x":"}"},"y":2} trailing'),
    { nested: { x: '}' }, y: 2 },
  );
});

test('validateAgentIntent drops fabricated paths, slices verbatim hunks, and accounts for 100% of files', async (t) => {
  const { review, patches } = await fixture(t);
  const digest = reviewDigest(review, patches);

  const intent = validateAgentIntent(
    {
      summary: 'Hardens checkout write boundary checks.',
      outsideIntent: [
        {
          title: 'Lockfile edited',
          reason: 'Lockfile changed without dependency updates.',
          risk: 'low',
          path: 'package-lock.json',
          startLine: 1,
          endLine: 1,
        },
        {
          title: 'Hallucinated file',
          reason: 'Should be dropped.',
          risk: 'high',
          path: 'src/does-not-exist.ts',
        },
      ],
      chapters: [
        {
          title: 'Enforce checkout boundary',
          summary: 'Resolves paths and blocks .git writes.',
          slices: [
            {
              path: 'src/auth.ts',
              tier: 'core',
              rationale: 'Blocks writes inside .git and resolves symlinks.',
              startLine: 4,
              endLine: 6,
            },
            {
              path: 'src/fabricated.ts',
              tier: 'core',
              rationale: 'Should be ignored.',
              startLine: 1,
              endLine: 5,
            },
          ],
        },
      ],
      mechanical: [
        { path: 'package-lock.json', reason: 'Generated lockfile' },
      ],
    },
    review,
    patches,
    digest,
    { provider: 'codex', providerLabel: 'Codex' },
  );

  assert.equal(intent.source, 'agent');
  assert.equal(intent.provider, 'codex');
  assert.equal(intent.chapters.length, 1);
  assert.equal(intent.chapters[0].slices.length, 1);
  assert.equal(intent.chapters[0].slices[0].path, 'src/auth.ts');
  assert.ok(
    intent.chapters[0].slices[0].lines.some((line) =>
      line.text.includes('resolved.includes(".git")'),
    ),
  );
  assert.equal(intent.outsideIntent.length, 1);
  assert.equal(intent.outsideIntent[0].path, 'package-lock.json');

  // Every uncovered changed file is folded into mechanical.
  const mechPaths = intent.mechanical.map((m) => m.path).sort();
  assert.deepEqual(mechPaths, ['package-lock.json', 'tests/auth.test.ts']);
  assert.equal(intent.coverage.totalFiles, 3);
  assert.equal(intent.coverage.mechanicalFiles, 2);
  assert.ok(intent.coverage.shownLines > 0);
  assert.ok(intent.coverage.shownLines <= intent.coverage.totalLines);
});

test('generateReviewIntent caches by digest, refreshes on demand, and falls back gracefully', async (t) => {
  const { repo, review, patches } = await fixture(t);
  let calls = 0;

  const fakeRunner = async () => {
    calls += 1;
    return {
      provider: 'codex',
      providerLabel: 'Codex',
      text: JSON.stringify({
        summary: `Run #${calls}`,
        outsideIntent: [],
        chapters: [
          {
            title: 'Boundary hardening',
            summary: 'Checks path containment.',
            slices: [
              {
                path: 'src/auth.ts',
                tier: 'core',
                rationale: 'Resolves target path.',
                startLine: 3,
                endLine: 6,
              },
            ],
          },
        ],
        mechanical: [],
      }),
    };
  };

  // Cache-only mode returns null without running any agent prompt.
  const emptyCache = await generateReviewIntent(review, patches, {
    mode: 'cache',
    runPrompt: fakeRunner,
  });
  assert.equal(emptyCache, null);
  assert.equal(calls, 0);

  const first = await generateReviewIntent(review, patches, {
    runPrompt: fakeRunner,
  });
  assert.ok(first);
  assert.equal(calls, 1);
  assert.equal(first.summary, 'Run #1');

  // Re-reading without refresh hits disk cache.
  const cached = await generateReviewIntent(review, patches, {
    runPrompt: fakeRunner,
  });
  assert.ok(cached);
  assert.equal(calls, 1);
  assert.equal(cached.summary, 'Run #1');

  // Explicit refresh bypasses cache.
  const refreshed = await generateReviewIntent(review, patches, {
    refresh: true,
    runPrompt: fakeRunner,
  });
  assert.ok(refreshed);
  assert.equal(calls, 2);
  assert.equal(refreshed.summary, 'Run #2');

  // Heuristic mode runs without calling an agent.
  const structural = await generateReviewIntent(review, patches, {
    mode: 'heuristic',
    refresh: true,
    useCache: false,
    runPrompt: fakeRunner,
  });
  assert.ok(structural);
  assert.equal(calls, 2);
  assert.equal(structural.source, 'heuristic');

  // Failing agent falls back to heuristic structural grouping.
  const fallback = await generateReviewIntent(review, patches, {
    refresh: true,
    useCache: false,
    runPrompt: async () => {
      throw new Error('Codex CLI not found');
    },
  });
  assert.ok(fallback);
  assert.equal(fallback.source, 'heuristic');
  assert.match(fallback.note ?? '', /Codex CLI not found/);
  assert.ok(fallback.chapters.length >= 1);
  assert.ok(
    fallback.mechanical.some((item) => item.path === 'package-lock.json'),
  );

  // HostService exposes reviewIntent (including cache-only checks) and providers cleanly.
  const service = new HostService();
  t.after(() => service.close());
  const list = await service.call('providers');
  assert.ok(Array.isArray(list));
  const fromHost = await service.call('reviewIntent', {
    review: { repo, base: 'main', head: 'feature' },
    mode: 'cache',
  });
  // Uses the cached agent result from `refreshed` above.
  assert.ok(fromHost);
  assert.equal(fromHost.digest, refreshed.digest);
  assert.equal(fromHost.summary, 'Run #2');
});
