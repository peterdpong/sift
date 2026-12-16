import { test, type TestContext } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, mkdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { inspect, reviewPatches, runGitText as git } from '../core/git';
import {
  buildHeuristicArchitecture,
  extractDependencySignals,
  generateReviewArchitecture,
  validateAgentArchitecture,
} from '../core/architecture';
import { reviewDigest } from '../core/review-analysis';
import { HostService } from '../core/host';

async function fixture(t: TestContext) {
  const repo = await mkdtemp(path.join(tmpdir(), 'sift-arch-'));
  t.after(() => rm(repo, { recursive: true, force: true }));
  await git(repo, ['init', '-b', 'main']);
  await git(repo, ['config', 'user.name', 'Review Test']);
  await git(repo, ['config', 'user.email', 'review@example.invalid']);

  await mkdir(path.join(repo, 'core'), { recursive: true });
  await mkdir(path.join(repo, 'native/app'), { recursive: true });
  await writeFile(path.join(repo, 'core/host.ts'), 'export const v = 1;\n');
  await writeFile(path.join(repo, 'native/app/view.rs'), 'fn render() {}\n');
  await git(repo, ['add', '.']);
  await git(repo, ['commit', '-m', 'Initial commit']);

  await git(repo, ['switch', '-c', 'feature']);
  await writeFile(
    path.join(repo, 'core/analyzer.ts'),
    'export function analyze() { return { nodes: [] }; }\n',
  );
  await writeFile(
    path.join(repo, 'core/host.ts'),
    'import { analyze } from "./analyzer";\nexport const run = () => analyze();\n',
  );
  await writeFile(
    path.join(repo, 'native/app/view.rs'),
    'fn render() { let _ = this.rpc("reviewArchitecture"); }\n',
  );
  await git(repo, ['add', '.']);
  await git(repo, ['commit', '-m', 'Add architecture analyzer and RPC']);

  const review = await inspect({ repo, base: 'main', head: 'feature' });
  const patches = await reviewPatches(review);
  return { repo, review, patches };
}

test('extractDependencySignals and heuristic builder capture module imports and RPC edges', async (t) => {
  const { review, patches } = await fixture(t);
  const signals = extractDependencySignals(patches);

  assert.ok(
    signals.some(
      (s) =>
        s.fromFile === 'core/host.ts' &&
        s.target === './analyzer' &&
        s.direction === 'added' &&
        s.relation === 'import',
    ),
  );
  assert.ok(
    signals.some(
      (s) =>
        s.fromFile === 'native/app/view.rs' &&
        s.target === 'reviewArchitecture' &&
        s.relation === 'rpc',
    ),
  );

  const diagram = buildHeuristicArchitecture(
    review,
    patches,
    reviewDigest(review, patches),
  );
  assert.equal(diagram.source, 'heuristic');
  assert.ok(diagram.layers.length >= 2);
  assert.ok(diagram.nodes.some((n) => n.id === 'host-rpc'));
  assert.ok(diagram.nodes.some((n) => n.id === 'core-analyzer' && n.kind === 'added'));
  assert.ok(
    diagram.edges.some(
      (e) => e.from === 'host-rpc' && e.to === 'core-analyzer' && e.kind === 'added',
    ),
  );
  assert.ok(
    diagram.edges.some(
      (e) => e.from === 'ui-app' && e.to === 'host-rpc' && e.label.includes('reviewArchitecture'),
    ),
  );
});

test('validateAgentArchitecture drops invalid files and dangling edges and hydrates real line counts', async (t) => {
  const { review, patches } = await fixture(t);
  const digest = reviewDigest(review, patches);

  const diagram = validateAgentArchitecture(
    {
      title: 'Architecture Diagram Pipeline',
      summary: 'Connects Desktop UI to Host RPC and new Analyzer.',
      layers: [
        { id: 'ui', label: 'UI' },
        { id: 'host', label: 'Host' },
        { id: 'unused', label: 'Unused Layer' },
      ],
      nodes: [
        {
          id: 'ui',
          label: 'Desktop UI',
          layer: 'ui',
          kind: 'modified',
          summary: 'Calls reviewArchitecture RPC.',
          files: ['native/app/view.rs', 'native/app/nonexistent.rs'],
        },
        {
          id: 'analyzer',
          label: 'Analyzer',
          layer: 'domain',
          kind: 'added',
          summary: 'Builds validated architecture graph.',
          files: ['core/analyzer.ts'],
        },
      ],
      edges: [
        { from: 'ui', to: 'analyzer', label: 'diagram JSON', kind: 'added' },
        { from: 'ui', to: 'ui', label: 'self loop', kind: 'modified' },
        { from: 'ui', to: 'missing-node', label: 'dangling', kind: 'added' },
      ],
    },
    review,
    digest,
    { provider: 'codex', providerLabel: 'Codex' },
  );

  assert.equal(diagram.source, 'agent');
  assert.deepEqual(
    diagram.layers.map((l) => l.id),
    ['ui', 'domain'],
  );
  const uiNode = diagram.nodes.find((n) => n.id === 'ui')!;
  assert.deepEqual(uiNode.files, ['native/app/view.rs']);
  assert.ok(uiNode.added > 0);
  assert.equal(diagram.edges.length, 1);
  assert.equal(diagram.edges[0].to, 'analyzer');
});

test('generateReviewArchitecture caches by digest, falls back cleanly, and works via HostService', async (t) => {
  const { repo, review, patches } = await fixture(t);
  let calls = 0;

  // Cache-only check returns null before anything is generated, without running an agent.
  const emptyCache = await generateReviewArchitecture(review, patches, {
    mode: 'cache',
    runPrompt: async () => {
      calls += 1;
      throw new Error('should not invoke agent in cache mode');
    },
  });
  assert.equal(emptyCache, null);
  assert.equal(calls, 0);

  const first = await generateReviewArchitecture(review, patches, {
    runPrompt: async () => {
      calls += 1;
      return {
        provider: 'codex',
        providerLabel: 'Codex',
        text: JSON.stringify({
          title: `Diagram #${calls}`,
          summary: 'Adds analyzer flow.',
          layers: [
            { id: 'ui', label: 'UI' },
            { id: 'core', label: 'Core' },
          ],
          nodes: [
            {
              id: 'view',
              label: 'View',
              layer: 'ui',
              kind: 'modified',
              summary: 'Renders graph.',
              files: ['native/app/view.rs'],
            },
            {
              id: 'analyzer',
              label: 'Analyzer',
              layer: 'core',
              kind: 'added',
              summary: 'Extracts graph.',
              files: ['core/analyzer.ts'],
            },
          ],
          edges: [
            { from: 'view', to: 'analyzer', label: 'RPC', kind: 'added' },
          ],
        }),
      };
    },
  });

  assert.ok(first);
  assert.equal(calls, 1);
  assert.equal(first.title, 'Diagram #1');

  const service = new HostService();
  t.after(() => service.close());
  const cachedFromHost = await service.call('reviewArchitecture', {
    review: { repo, base: 'main', head: 'feature' },
    mode: 'cache',
  });
  assert.ok(cachedFromHost);
  assert.equal(cachedFromHost.digest, first.digest);
  assert.equal(cachedFromHost.title, 'Diagram #1');

  const fallback = await generateReviewArchitecture(review, patches, {
    refresh: true,
    useCache: false,
    runPrompt: async () => {
      throw new Error('offline');
    },
  });
  assert.ok(fallback);
  assert.equal(fallback.source, 'heuristic');
  assert.match(fallback.note ?? '', /offline/);
  assert.ok(fallback.nodes.length >= 2);
});
