export type Provider = 'codex' | 'claude' | 'antigravity';

export type AgentMode = 'ask' | 'apply';

export type RunStatus = 'running' | 'completed' | 'failed' | 'cancelled';

export type AgentEvent = {
  kind: 'message' | 'activity' | 'error';
  text: string;
  id?: string;
};

export type AgentApproval = { id: string; title: string; detail: string };

export const CLIENT_INFO = {
  name: 'sift',
  title: 'Sift',
  version: '0.1.0',
} as const;

export const MAX_EVENT_TEXT_LENGTH = 50_000;

export type ProviderCapabilities = {
  resume: boolean;
  approvals: boolean;
  streaming: boolean;
};

export type ProviderInfo<Id extends string = Provider> = {
  id: Id;
  label: string;
  transport: string;
  installHint: string;
  available: boolean;
  capabilities: ProviderCapabilities;
};

// The UI and review runner never handle provider wire messages or credentials.
export interface ProviderTurn {
  executable: string;
  cwd: string;
  mode: AgentMode;
  prompt: string;
  sessionId?: string;
  signal: AbortSignal;
  emit(event: AgentEvent): void;
  saveSession(id: string): Promise<void>;
  approve(
    request: Omit<AgentApproval, 'id'>,
    signal?: AbortSignal,
  ): Promise<boolean>;
}

export interface ProviderAdapter<Id extends string = Provider> {
  id: Id;
  label: string;
  transport: string;
  binaries: readonly string[];
  extraSearchDirs?: readonly string[];
  installHint: string;
  capabilities: ProviderCapabilities;
  run(turn: ProviderTurn): Promise<void>;
}
