import { execFile } from 'node:child_process';
import { providerAdapter } from './agents';
import { findExecutable } from './agents/executable';

export type ConnectionState = 'ready' | 'signedOut' | 'missing' | 'error';

export type ConnectionStatus = {
  id: string;
  name: string;
  description: string;
  state: ConnectionState;
  path?: string;
  version?: string;
  account?: string;
  detail?: string;
};

type Output = { code: number; stdout: string; stderr: string };

type Auth = { signedIn: boolean; account?: string; detail?: string };

type ClaudeAuthStatusPayload = {
  loggedIn: boolean;
  authMethod?: string;
  apiProvider?: string;
  email?: string;
};

export type ConnectionDefinition = {
  id: string;
  name: string;
  description: string;
  binaries: readonly string[];
  extraSearchDirs?: readonly string[];
  versionArgs: string[];
  parseVersion: (output: string) => string | undefined;
  installHint: string;
  auth?: (executable: string) => Promise<Auth>;
};

const TIMEOUT_MS = 5000;

function run(executable: string, args: string[]): Promise<Output> {
  return new Promise((resolve, reject) => {
    execFile(
      executable,
      args,
      {
        timeout: TIMEOUT_MS,
        encoding: 'utf8',
        env: { ...process.env, NO_COLOR: '1' },
      },
      (error, stdout, stderr) => {
        if (error && typeof error.code !== 'number') {
          reject(error);
          return;
        }
        resolve({
          code: typeof error?.code === 'number' ? error.code : 0,
          stdout,
          stderr,
        });
      },
    );
  });
}

function parseSemver(output: string) {
  return /\bv?(\d+\.\d+\.\d+(?:[-+.\w]*)?)\b/.exec(output)?.[1];
}

function isOptionalString(value: unknown): value is string | undefined {
  return value === undefined || value === null || typeof value === 'string';
}

function isClaudeAuthStatusPayload(
  value: unknown,
): value is ClaudeAuthStatusPayload {
  if (typeof value !== 'object' || value === null) return false;
  if (!('loggedIn' in value) || typeof value.loggedIn !== 'boolean') {
    return false;
  }
  if ('authMethod' in value && !isOptionalString(value.authMethod)) {
    return false;
  }
  if ('apiProvider' in value && !isOptionalString(value.apiProvider)) {
    return false;
  }
  if ('email' in value && !isOptionalString(value.email)) {
    return false;
  }
  return true;
}

function parseJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

export function parseGhVersion(output: string) {
  return /gh version (\S+)/.exec(output)?.[1];
}

export function parseGhAuth(output: Output): Auth {
  const text = `${output.stdout}\n${output.stderr}`;
  const account = /Logged in to \S+ (?:account|as) ([^\s(]+)/.exec(text)?.[1];
  if (output.code === 0 && account) {
    return { signedIn: true, account };
  }
  return { signedIn: false, detail: 'Run gh auth login in a terminal.' };
}

export function parseClaudeVersion(output: string) {
  return parseSemver(output);
}

export function parseClaudeAuth(output: Output): Auth {
  const parsed = parseJson(output.stdout.trim());
  if (isClaudeAuthStatusPayload(parsed)) {
    if (output.code === 0 && parsed.loggedIn) {
      if (parsed.email) {
        return { signedIn: true, account: parsed.email };
      }
      let detail: string | undefined;
      if (parsed.authMethod === 'api_key') {
        detail = 'Signed in with API key';
      } else if (parsed.authMethod === 'oauth_token') {
        detail = 'Signed in with OAuth token';
      } else if (parsed.authMethod === 'claude.ai') {
        detail = 'Signed in with Claude.ai';
      } else if (parsed.apiProvider && parsed.apiProvider !== 'firstParty') {
        detail = `Signed in via ${parsed.apiProvider}`;
      } else if (parsed.authMethod && parsed.authMethod !== 'none') {
        detail = `Signed in with ${parsed.authMethod}`;
      }
      return { signedIn: true, ...(detail ? { detail } : {}) };
    }
    return {
      signedIn: false,
      detail: 'Run claude auth login in a terminal.',
    };
  }
  const text = `${output.stdout}\n${output.stderr}`.trim();
  if (
    output.code !== 0 &&
    text &&
    !/not logged in|logged out|not authenticated/i.test(text)
  ) {
    throw new Error(text);
  }
  return {
    signedIn: false,
    detail: 'Run claude auth login in a terminal.',
  };
}

export function parseCodexVersion(output: string) {
  return parseSemver(output);
}

export function parseCodexAuth(output: Output): Auth {
  const text = `${output.stdout}\n${output.stderr}`;
  if (output.code === 0 && /logged in/i.test(text)) {
    const rawMethod = /logged in using\s+([^\r\n]+)/i.exec(text)?.[1]?.trim();
    let detail: string | undefined;
    if (rawMethod) {
      if (/^an?\s+api key\b/i.test(rawMethod)) {
        detail = 'Signed in with API key';
      } else {
        const cleaned = rawMethod.replace(/\s+-\s+\S+.*$/, '').trim();
        detail = cleaned ? `Signed in with ${cleaned}` : undefined;
      }
    }
    return { signedIn: true, ...(detail ? { detail } : {}) };
  }
  const trimmed = text.trim();
  if (
    output.code !== 0 &&
    trimmed &&
    /unrecognized|unknown (?:sub)?command|unexpected argument/i.test(trimmed)
  ) {
    throw new Error(trimmed);
  }
  return { signedIn: false, detail: 'Run codex login in a terminal.' };
}

const claudeProvider = providerAdapter('claude');
const codexProvider = providerAdapter('codex');

export const CONNECTIONS: ConnectionDefinition[] = [
  {
    id: 'gh',
    name: 'GitHub CLI',
    description: 'Pull requests',
    binaries: ['gh'],
    versionArgs: ['--version'],
    parseVersion: parseGhVersion,
    installHint: 'Install it with brew install gh.',
    auth: async (executable) =>
      parseGhAuth(
        await run(executable, ['auth', 'status', '--hostname', 'github.com']),
      ),
  },
  {
    id: claudeProvider.id,
    name: claudeProvider.label,
    description: 'Review agent',
    binaries: claudeProvider.binaries,
    extraSearchDirs: claudeProvider.extraSearchDirs,
    versionArgs: ['--version'],
    parseVersion: parseClaudeVersion,
    installHint: 'Install the Claude Code CLI, or set SIFT_CLAUDE_PATH.',
    auth: async (executable) =>
      parseClaudeAuth(await run(executable, ['auth', 'status', '--json'])),
  },
  {
    id: codexProvider.id,
    name: codexProvider.label,
    description: 'Review agent',
    binaries: codexProvider.binaries,
    extraSearchDirs: codexProvider.extraSearchDirs,
    versionArgs: ['--version'],
    parseVersion: parseCodexVersion,
    installHint: 'Install the Codex CLI, or set SIFT_CODEX_PATH.',
    auth: async (executable) =>
      parseCodexAuth(await run(executable, ['login', 'status'])),
  },
];

export async function checkConnection(
  definition: ConnectionDefinition,
): Promise<ConnectionStatus> {
  const base = {
    id: definition.id,
    name: definition.name,
    description: definition.description,
  };
  const executable = await findExecutable(definition);
  if (!executable) {
    return { ...base, state: 'missing', detail: definition.installHint };
  }
  try {
    const [output, auth] = await Promise.all([
      run(executable, definition.versionArgs),
      definition.auth
        ? definition.auth(executable)
        : Promise.resolve(undefined),
    ]);
    const version = definition.parseVersion(
      `${output.stdout}\n${output.stderr}`,
    );
    if (!auth) {
      return { ...base, state: 'ready', path: executable, version };
    }
    return {
      ...base,
      state: auth.signedIn ? 'ready' : 'signedOut',
      path: executable,
      version,
      account: auth.account,
      detail: auth.detail,
    };
  } catch (error) {
    return {
      ...base,
      state: 'error',
      path: executable,
      detail: error instanceof Error ? error.message : String(error),
    };
  }
}

export function checkConnections(definitions = CONNECTIONS) {
  return Promise.all(definitions.map(checkConnection));
}
