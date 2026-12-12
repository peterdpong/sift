import { writeFile, chmod } from 'node:fs/promises';

// A real subprocess speaking the ACP v1 JSON-RPC 2.0 stdio protocol; no inference or login.
export async function writeFakeAntigravity(
  file: string,
  turn: string,
  setup = '',
) {
  await writeFile(
    file,
    `#!${process.execPath}
const fs = require('node:fs');
const { randomUUID } = require('node:crypto');
const assert = require('node:assert/strict');
let initialized = false;
let sessionId;
let promptId;
const send = value => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...value }) + '\\n');
const update = (payload, sid = sessionId) => send({ method: 'session/update', params: { sessionId: sid, update: payload } });
const chunk = (text, messageId, sid = sessionId) => update({ sessionUpdate: 'agent_message_chunk', ...(messageId ? { messageId } : {}), content: { type: 'text', text } }, sid);
const toolCall = (toolCallId, fields = {}) => update({ sessionUpdate: 'tool_call', toolCallId, status: 'pending', ...fields });
const toolUpdate = (toolCallId, fields = {}) => update({ sessionUpdate: 'tool_call_update', toolCallId, ...fields });
const finish = (stopReason = 'end_turn') => send({ id: promptId, result: { stopReason } });
let capabilities = { loadSession: true, sessionCapabilities: { resume: true } };
let modes = {
  currentModeId: 'default',
  availableModes: [
    { id: 'default', name: 'Default' },
    { id: 'plan', name: 'Plan' },
  ],
};
let configOptions = null;
${setup}
require('node:readline').createInterface({ input: process.stdin }).on('line', line => {
  if (!line) return;
  const message = JSON.parse(line);
  assert.equal(message.jsonrpc, '2.0');
  if (!message.method) {
    if (globalThis.onReply) globalThis.onReply(message);
    return;
  }
  if (message.method === 'initialize') {
    assert.equal(message.params.protocolVersion, 1);
    initialized = true;
    send({ id: message.id, result: { protocolVersion: 1, agentCapabilities: capabilities, agentInfo: { name: 'antigravity-acp', version: '0.1.0' } } });
    return;
  }
  assert.ok(initialized, 'initialize must run first');
  if (message.method === 'session/new') {
    sessionId = randomUUID();
    if (globalThis.onSession) globalThis.onSession(message, sessionId);
    send({ id: message.id, result: { sessionId, ...(modes ? { modes } : {}), ...(configOptions ? { configOptions } : {}) } });
    return;
  }
  if (message.method === 'session/resume') {
    if (globalThis.onResume && globalThis.onResume(message) === false) {
      send({ id: message.id, error: { code: -32000, message: 'Session not found' } });
      return;
    }
    sessionId = message.params.sessionId;
    send({ id: message.id, result: { sessionId, ...(modes ? { modes } : {}), ...(configOptions ? { configOptions } : {}) } });
    return;
  }
  if (message.method === 'session/load') {
    sessionId = message.params.sessionId;
    if (globalThis.onLoad) globalThis.onLoad(message, sessionId);
    send({ id: message.id, result: { sessionId, ...(modes ? { modes } : {}), ...(configOptions ? { configOptions } : {}) } });
    return;
  }
  if (message.method === 'session/set_mode') {
    if (globalThis.onSetMode) globalThis.onSetMode(message.params);
    send({ id: message.id, result: {} });
    return;
  }
  if (message.method === 'session/set_config_option') {
    if (globalThis.onSetConfigOption) globalThis.onSetConfigOption(message.params);
    send({ id: message.id, result: {} });
    return;
  }
  if (message.method === 'session/cancel') {
    if (globalThis.onCancel) globalThis.onCancel(message.params);
    return;
  }
  if (message.method === 'session/prompt') {
    assert.equal(message.params.sessionId, sessionId);
    promptId = message.id;
    const prompt = message.params.prompt[0].text;
    ${turn}
    return;
  }
  send({ id: message.id, error: { code: -32601, message: 'Unexpected method: ' + message.method } });
});
`,
  );
  await chmod(file, 0o755);
}
