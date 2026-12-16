import path from 'node:path';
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

export type ArchitectureChangeKind =
  | 'added'
  | 'modified'
  | 'removed'
  | 'unchanged';

export type ArchitectureLayer = {
  id: string;
  label: string;
};

export type ArchitectureNode = {
  id: string;
  label: string;
  layer: string;
  kind: ArchitectureChangeKind;
  summary: string;
  files: string[];
  added: number;
  removed: number;
};

export type ArchitectureEdge = {
  id: string;
  from: string;
  to: string;
  label: string;
  kind: ArchitectureChangeKind;
};

export type ArchitectureDiagram = {
  version: 1;
  digest: string;
  generatedAt: string;
  source: 'agent' | 'heuristic';
  provider?: string;
  providerLabel?: string;
  note?: string;
  title: string;
  summary: string;
  layers: ArchitectureLayer[];
  nodes: ArchitectureNode[];
  edges: ArchitectureEdge[];
};

export type DependencySignal = {
  fromFile: string;
  target: string;
  direction: 'added' | 'removed';
  relation: 'import' | 'rpc';
};

const MAX_NODES = 16;
const MAX_EDGES = 32;
const MAX_PROMPT_PATCH_CHARS = 28_000;

const TS_IMPORT =
  /(?:import\s+(?:type\s+)?[\s\S]*?\s+from\s+|export\s+[\s\S]*?\s+from\s+|import\s*\(\s*)['"]([^'"]+)['"]/;
const RUST_USE = /\buse\s+(?:crate|super)::([a-zA-Z0-9_]+)(?:::([a-zA-Z0-9_]+))?/;
const RUST_MOD = /\bmod\s+([a-zA-Z0-9_]+)\s*;/;
const RPC_CALL = /\.(?:rpc|rpc_quiet|call)\(\s*['"]([a-zA-Z0-9_-]+)['"]/;

/**
 * Scan added and removed diff lines for module imports and RPC boundary calls.
 */
export function extractDependencySignals(
  patches: readonly ReviewPatch[],
): DependencySignal[] {
  const signals: DependencySignal[] = [];
  const seen = new Set<string>();

  const record = (signal: DependencySignal) => {
    const key = `${signal.fromFile}\0${signal.target}\0${signal.direction}\0${signal.relation}`;
    if (!seen.has(key)) {
      seen.add(key);
      signals.push(signal);
    }
  };

  for (const patch of patches) {
    if (!patch.patch || patch.tooLarge || patch.error) continue;
    for (const line of patch.patch.split(/\r?\n/)) {
      if (line.startsWith('+++') || line.startsWith('---')) continue;
      const direction = line.startsWith('+')
        ? 'added'
        : line.startsWith('-')
          ? 'removed'
          : null;
      if (!direction) continue;
      const body = line.slice(1);

      const tsMatch = TS_IMPORT.exec(body);
      if (tsMatch) {
        record({
          fromFile: patch.path,
          target: tsMatch[1],
          direction,
          relation: 'import',
        });
      }

      const rustUse = RUST_USE.exec(body);
      if (rustUse) {
        const target = rustUse[2]
          ? `${rustUse[1]}/${rustUse[2]}`
          : rustUse[1];
        record({
          fromFile: patch.path,
          target,
          direction,
          relation: 'import',
        });
      }

      const rustMod = RUST_MOD.exec(body);
      if (rustMod) {
        record({
          fromFile: patch.path,
          target: rustMod[1],
          direction,
          relation: 'import',
        });
      }

      const rpcMatch = RPC_CALL.exec(body);
      if (rpcMatch) {
        record({
          fromFile: patch.path,
          target: rpcMatch[1],
          direction,
          relation: 'rpc',
        });
      }
    }
  }

  return signals;
}

function componentKeyForFile(filePath: string): {
  id: string;
  label: string;
  layerId: string;
  layerLabel: string;
} {
  const parts = filePath.split('/');
  const first = parts[0] ?? 'root';
  const second = parts[1];

  if (first === 'native' || first === 'app' || first === 'ui' || first === 'web') {
    if (second === 'diff') {
      return {
        id: 'ui-diff',
        label: 'Diff Engine',
        layerId: 'ui',
        layerLabel: 'UI & Presentation',
      };
    }
    if (second === 'app' && parts[2]) {
      const stem = parts[2].replace(/\.[^.]+$/, '');
      if (stem.includes('intent') || stem.includes('depth') || stem.includes('architecture')) {
        return {
          id: 'ui-review-views',
          label: 'AI Review Views',
          layerId: 'ui',
          layerLabel: 'UI & Presentation',
        };
      }
      return {
        id: 'ui-app',
        label: 'Desktop UI',
        layerId: 'ui',
        layerLabel: 'UI & Presentation',
      };
    }
    return {
      id: 'ui-shell',
      label: 'Native Shell',
      layerId: 'ui',
      layerLabel: 'UI & Presentation',
    };
  }

  if (first === 'core' || first === 'src' || first === 'server') {
    if (second === 'agents' || second === 'providers') {
      return {
        id: 'core-agents',
        label: 'Agent Runtime',
        layerId: 'external',
        layerLabel: 'Agents & External',
      };
    }
    if (second === 'git') {
      return {
        id: 'core-git',
        label: 'Git Engine',
        layerId: 'domain',
        layerLabel: 'Core & Domain',
      };
    }
    if (second && second.includes('.')) {
      const stem = second.replace(/\.[^.]+$/, '');
      if (stem === 'host' || stem === 'main') {
        return {
          id: 'host-rpc',
          label: 'Host RPC Service',
          layerId: 'host',
          layerLabel: 'Host & Orchestration',
        };
      }
      return {
        id: `core-${stem}`,
        label: titleCase(stem),
        layerId: 'domain',
        layerLabel: 'Core & Domain',
      };
    }
    if (second) {
      return {
        id: `${first}-${second}`,
        label: titleCase(second),
        layerId: 'domain',
        layerLabel: 'Core & Domain',
      };
    }
  }

  if (first === 'tests' || first === '__tests__') {
    return {
      id: 'tests',
      label: 'Test Suite',
      layerId: 'verification',
      layerLabel: 'Verification',
    };
  }

  if (parts.length === 1) {
    return {
      id: 'config',
      label: 'Project Config',
      layerId: 'domain',
      layerLabel: 'Core & Domain',
    };
  }

  return {
    id: `mod-${first}`,
    label: titleCase(first),
    layerId: 'domain',
    layerLabel: 'Core & Domain',
  };
}

function titleCase(raw: string): string {
  return raw
    .split(/[-_/]+/)
    .filter(Boolean)
    .map((word) => word[0].toUpperCase() + word.slice(1))
    .join(' ');
}

function resolveImportComponent(
  fromFile: string,
  target: string,
  componentByFile: Map<string, string>,
): string | null {
  if (target.startsWith('.')) {
    const resolved = path.posix.normalize(
      path.posix.join(path.posix.dirname(fromFile), target),
    );
    for (const [file, compId] of componentByFile) {
      const noExt = file.replace(/\.[^.]+$/, '');
      if (
        file === resolved ||
        noExt === resolved ||
        noExt === `${resolved}/index` ||
        file.startsWith(`${resolved}/`)
      ) {
        return compId;
      }
    }
    return componentKeyForFile(resolved).id;
  }

  for (const [file, compId] of componentByFile) {
    if (file.includes(target)) {
      return compId;
    }
  }
  return null;
}

const LAYER_ORDER = ['ui', 'host', 'domain', 'external', 'verification'];

/**
 * Deterministic structural architecture diagram derived from real changed modules
 * and import/RPC dependency signals.
 */
export function buildHeuristicArchitecture(
  review: Review,
  patches: readonly ReviewPatch[],
  digest: string,
  note?: string,
): ArchitectureDiagram {
  const groups = new Map<
    string,
    {
      id: string;
      label: string;
      layerId: string;
      layerLabel: string;
      files: string[];
      statuses: Set<string>;
      added: number;
      removed: number;
    }
  >();
  const componentByFile = new Map<string, string>();

  for (const file of review.files) {
    const info = componentKeyForFile(file.path);
    componentByFile.set(file.path, info.id);
    let group = groups.get(info.id);
    if (!group) {
      group = {
        ...info,
        files: [],
        statuses: new Set(),
        added: 0,
        removed: 0,
      };
      groups.set(info.id, group);
    }
    group.files.push(file.path);
    group.statuses.add(file.status);
    group.added += file.added;
    group.removed += file.removed;
  }

  const nodes: ArchitectureNode[] = [...groups.values()]
    .slice(0, MAX_NODES)
    .map((group) => {
      const allAdded = [...group.statuses].every(
        (status) => status === 'A' || status === '?',
      );
      const allRemoved = [...group.statuses].every((status) => status === 'D');
      const kind: ArchitectureChangeKind = allAdded
        ? 'added'
        : allRemoved
          ? 'removed'
          : 'modified';
      return {
        id: group.id,
        label: group.label,
        layer: group.layerId,
        kind,
        summary: '',
        files: group.files,
        added: group.added,
        removed: group.removed,
      };
    });

  const nodeIds = new Set(nodes.map((node) => node.id));
  const layerMap = new Map<string, string>();
  for (const group of groups.values()) {
    if (nodeIds.has(group.id)) {
      layerMap.set(group.layerId, group.layerLabel);
    }
  }
  const layers: ArchitectureLayer[] = [...layerMap.entries()]
    .sort((a, b) => {
      const ia = LAYER_ORDER.indexOf(a[0]);
      const ib = LAYER_ORDER.indexOf(b[0]);
      return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
    })
    .map(([id, label]) => ({ id, label }));

  const signals = extractDependencySignals(patches);
  const edgeMap = new Map<
    string,
    { from: string; to: string; labels: Set<string>; dirs: Set<'added' | 'removed'> }
  >();

  for (const signal of signals) {
    const fromId = componentByFile.get(signal.fromFile);
    if (!fromId || !nodeIds.has(fromId)) continue;

    let toId: string | null = null;
    if (signal.relation === 'rpc') {
      toId = nodeIds.has('host-rpc') ? 'host-rpc' : null;
    } else {
      toId = resolveImportComponent(signal.fromFile, signal.target, componentByFile);
    }

    if (!toId || toId === fromId || !nodeIds.has(toId)) continue;
    const key = `${fromId}->${toId}`;
    let entry = edgeMap.get(key);
    if (!entry) {
      entry = { from: fromId, to: toId, labels: new Set(), dirs: new Set() };
      edgeMap.set(key, entry);
    }
    entry.dirs.add(signal.direction);
    entry.labels.add(
      signal.relation === 'rpc' ? `rpc:${signal.target}` : 'imports',
    );
  }

  const edges: ArchitectureEdge[] = [...edgeMap.values()]
    .slice(0, MAX_EDGES)
    .map((entry, index) => {
      const kind: ArchitectureChangeKind =
        entry.dirs.has('added') && entry.dirs.has('removed')
          ? 'modified'
          : entry.dirs.has('added')
            ? 'added'
            : 'removed';
      const labels = [...entry.labels];
      return {
        id: `edge-${index + 1}`,
        from: entry.from,
        to: entry.to,
        label: labels.slice(0, 2).join(', '),
        kind,
      };
    });

  return {
    version: 1,
    digest,
    generatedAt: new Date().toISOString(),
    source: 'heuristic',
    ...(note ? { note } : {}),
    title: review.pullRequest?.title || review.name,
    summary: '',
    layers,
    nodes,
    edges,
  };
}

function buildArchitecturePrompt(
  review: Review,
  patches: readonly ReviewPatch[],
  signals: readonly DependencySignal[],
): string {
  const patchByPath = new Map(patches.map((patch) => [patch.path, patch]));
  const lines = [
    'You are generating an Architecture Changes Diagram for a code review in Sift.',
    'Identify the 3 to 12 most meaningful architectural components affected by this diff, organize them into 2 to 4 ordered layers (left-to-right data/control flow), and describe the changed dependencies/data flows between them.',
    'Do NOT invent file paths. Every path in `files` must match a changed file listed below.',
    '',
    'Return ONLY a single JSON object matching this exact schema (no prose outside JSON):',
    '{',
    '  "title": "short diagram title",',
    '  "summary": "1-2 sentences describing the architectural shift",',
    '  "layers": [',
    '    { "id": "ui", "label": "UI Layer" },',
    '    { "id": "host", "label": "Host / RPC" },',
    '    { "id": "core", "label": "Core Domain" }',
    '  ],',
    '  "nodes": [',
    '    { "id": "intent-view", "label": "Intent View", "layer": "ui", "kind": "added|modified|removed|unchanged", "summary": "1 sentence on what changed in this component", "files": ["exact/path.rs"] }',
    '  ],',
    '  "edges": [',
    '    { "from": "intent-view", "to": "host-rpc", "label": "reviewIntent RPC", "kind": "added|modified|removed|unchanged" }',
    '  ]',
    '}',
    '',
    `Repository: ${review.name}`,
    `Comparison: ${review.base} -> ${review.head} (${review.mode})`,
  ];

  if (review.pullRequest) {
    lines.push(
      `Pull Request #${review.pullRequest.number}: ${review.pullRequest.title}`,
    );
    if (review.pullRequest.body.trim()) {
      lines.push(
        `PR Description:\n${review.pullRequest.body.trim().slice(0, 1500)}`,
      );
    }
  }

  lines.push('', 'Changed files:');
  for (const file of review.files) {
    lines.push(`- ${file.status} ${file.path} (+${file.added}/-${file.removed})`);
  }

  if (signals.length > 0) {
    lines.push('', 'Detected import & RPC signals:');
    for (const signal of signals.slice(0, 60)) {
      lines.push(
        `- [${signal.direction}] ${signal.fromFile} -> ${signal.target} (${signal.relation})`,
      );
    }
  }

  lines.push('', 'Patch excerpts:');
  let budget = MAX_PROMPT_PATCH_CHARS;
  for (const file of review.files) {
    const patch = patchByPath.get(file.path);
    if (!patch || !patch.patch || patch.tooLarge || patch.error) continue;
    if (budget <= 0) break;
    const chunk =
      patch.patch.length > budget
        ? `${patch.patch.slice(0, budget)}\n... (truncated)`
        : patch.patch;
    lines.push(chunk);
    budget -= chunk.length;
  }

  return lines.join('\n');
}

function asKind(value: unknown): ArchitectureChangeKind {
  if (
    value === 'added' ||
    value === 'modified' ||
    value === 'removed' ||
    value === 'unchanged'
  ) {
    return value;
  }
  return 'modified';
}

function nonEmpty(value: unknown): string | null {
  return typeof value === 'string' && value.trim() ? value.trim() : null;
}

/**
 * Validate an AI-generated architecture diagram strictly against real review files,
 * hydrate exact line counts, drop dangling edges, and normalize layers.
 */
export function validateAgentArchitecture(
  raw: unknown,
  review: Review,
  digest: string,
  meta: { provider: string; providerLabel: string },
): ArchitectureDiagram {
  if (!raw || typeof raw !== 'object') {
    throw new Error('Architecture diagram must be a JSON object.');
  }
  const obj = raw as Record<string, unknown>;
  const fileByPath = new Map(review.files.map((file) => [file.path, file]));

  const layers: ArchitectureLayer[] = [];
  const layerIds = new Set<string>();
  const rawLayers = Array.isArray(obj.layers) ? obj.layers : [];
  for (const item of rawLayers) {
    if (!item || typeof item !== 'object') continue;
    const rec = item as Record<string, unknown>;
    const id = nonEmpty(rec.id);
    const label = nonEmpty(rec.label) ?? id;
    if (id && label && !layerIds.has(id)) {
      layerIds.add(id);
      layers.push({ id, label });
    }
  }

  const nodes: ArchitectureNode[] = [];
  const nodeIds = new Set<string>();
  const rawNodes = Array.isArray(obj.nodes) ? obj.nodes : [];
  for (const item of rawNodes) {
    if (nodes.length >= MAX_NODES) break;
    if (!item || typeof item !== 'object') continue;
    const rec = item as Record<string, unknown>;
    const id = nonEmpty(rec.id);
    const label = nonEmpty(rec.label);
    if (!id || !label || nodeIds.has(id)) continue;

    const layer = nonEmpty(rec.layer) ?? layers[0]?.id ?? 'core';
    if (!layerIds.has(layer)) {
      layerIds.add(layer);
      layers.push({ id: layer, label: titleCase(layer) });
    }

    const rawFiles = Array.isArray(rec.files) ? rec.files : [];
    const files: string[] = [];
    const seenFiles = new Set<string>();
    let added = 0;
    let removed = 0;
    for (const candidate of rawFiles) {
      const f = nonEmpty(candidate);
      if (f && fileByPath.has(f) && !seenFiles.has(f)) {
        seenFiles.add(f);
        files.push(f);
        const info = fileByPath.get(f)!;
        added += info.added;
        removed += info.removed;
      }
    }

    nodeIds.add(id);
    nodes.push({
      id,
      label,
      layer,
      kind: asKind(rec.kind),
      summary: nonEmpty(rec.summary) ?? `${label} component`,
      files,
      added,
      removed,
    });
  }

  if (nodes.length === 0) {
    throw new Error('Architecture diagram did not include any valid nodes.');
  }

  const edges: ArchitectureEdge[] = [];
  const seenEdges = new Set<string>();
  const rawEdges = Array.isArray(obj.edges) ? obj.edges : [];
  for (const item of rawEdges) {
    if (edges.length >= MAX_EDGES) break;
    if (!item || typeof item !== 'object') continue;
    const rec = item as Record<string, unknown>;
    const from = nonEmpty(rec.from);
    const to = nonEmpty(rec.to);
    if (!from || !to || from === to) continue;
    if (!nodeIds.has(from) || !nodeIds.has(to)) continue;
    const label = nonEmpty(rec.label) ?? '';
    const key = `${from}->${to}:${label}`;
    if (seenEdges.has(key)) continue;
    seenEdges.add(key);
    edges.push({
      id: `edge-${edges.length + 1}`,
      from,
      to,
      label,
      kind: asKind(rec.kind),
    });
  }

  // Keep only layers that have at least one node.
  const usedLayers = new Set(nodes.map((node) => node.layer));
  const activeLayers = layers.filter((layer) => usedLayers.has(layer.id));

  return {
    version: 1,
    digest,
    generatedAt: new Date().toISOString(),
    source: 'agent',
    provider: meta.provider,
    providerLabel: meta.providerLabel,
    title:
      nonEmpty(obj.title) ??
      review.pullRequest?.title ??
      `${review.name} architecture changes`,
    summary:
      nonEmpty(obj.summary) ??
      `Architectural view across ${nodes.length} components and ${edges.length} connections.`,
    layers: activeLayers,
    nodes,
    edges,
  };
}

export async function generateReviewArchitecture(
  review: Review,
  patches: readonly ReviewPatch[],
  options: {
    mode?: AnalysisMode;
    refresh?: boolean;
    provider?: Provider;
    runPrompt?: AgentPromptRunner;
    useCache?: boolean;
  } = {},
): Promise<ArchitectureDiagram | null> {
  const digest = reviewDigest(review, patches);
  const cacheFile = `architecture-${review.scopeKey}.json`;
  const useCache = options.useCache !== false;
  const mode = options.mode ?? 'agent';

  if (useCache && !options.refresh) {
    const cached = await readAnalysisCache<ArchitectureDiagram>(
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
      title: 'No architectural changes',
      summary: 'No changed files in this comparison.',
      layers: [],
      nodes: [],
      edges: [],
    };
  }

  if (mode === 'heuristic') {
    const heuristic = buildHeuristicArchitecture(review, patches, digest);
    if (useCache) {
      await writeAnalysisCache(review.repo, cacheFile, heuristic);
    }
    return heuristic;
  }

  const signals = extractDependencySignals(patches);
  const runPrompt = options.runPrompt ?? runReadOnlyAgentPrompt;
  try {
    const prompt = buildArchitecturePrompt(review, patches, signals);
    const response = await runPrompt({
      repo: review.repo,
      prompt,
      provider: options.provider,
    });
    const parsed = extractJsonObject(response.text);
    const diagram = validateAgentArchitecture(parsed, review, digest, {
      provider: response.provider,
      providerLabel: response.providerLabel,
    });
    if (useCache) {
      await writeAnalysisCache(review.repo, cacheFile, diagram);
    }
    return diagram;
  } catch (error) {
    const reason =
      error instanceof Error ? error.message : 'Local agent unavailable.';
    const fallback = buildHeuristicArchitecture(
      review,
      patches,
      digest,
      `Showing structural module graph (${reason})`,
    );
    if (useCache) {
      await writeAnalysisCache(review.repo, cacheFile, fallback);
    }
    return fallback;
  }
}
