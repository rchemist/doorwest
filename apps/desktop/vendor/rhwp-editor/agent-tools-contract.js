/**
 * `agent-tools-v1` 계약 — SDK 가 응답을, SDK 와 studio 가 호출 인자를 같은 검사로 본다.
 */
function contractError(code, message) {
  const error = new TypeError(message);
  error.code = code;
  return error;
}

function record(value, label, code) {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw contractError(code, `${label} must be an object`);
  }
  return value;
}

function exactKeys(value, keys, label, code) {
  const actual = Object.keys(value).sort();
  const expected = [...keys].sort();
  if (actual.length !== expected.length || actual.some((key, index) => key !== expected[index])) {
    throw contractError(code, `${label} has invalid fields`);
  }
}

function safeInteger(value, label, minimum, code) {
  if (!Number.isSafeInteger(value) || value < minimum) {
    throw contractError(code, `${label} must be a safe integer >= ${minimum}`);
  }
}

function boolean(value, label, code) {
  if (typeof value !== 'boolean') throw contractError(code, `${label} must be boolean`);
}

const AGENT_TOOL_KINDS = ['read', 'write', 'command'];
const AGENT_TOOL_CODES = ['REFUSED', 'STALE', 'NO_DOCUMENT', 'UNKNOWN_TOOL', 'INVALID_INPUT', 'FAILED'];
const BOUNDARY_ID = /^[A-Za-z0-9_-]{1,64}$/;

function string(value, label, code) {
  if (typeof value !== 'string') throw contractError(code, `${label} must be a string`);
}

/**
 * `agent-tools-v1` 호출 인자. SDK 와 studio 가 같은 검사를 쓴다. 도구 이름의 존재와 입력 모양은
 * studio 가 결과 코드(UNKNOWN_TOOL·INVALID_INPUT)로 답하므로 여기서 보지 않는다.
 */
export function validateAgentToolCall(name, input, options) {
  const code = 'INVALID_COMMAND';
  if (typeof name !== 'string' || name.length === 0) throw contractError(code, 'name must be a non-empty string');
  const checked = options === undefined ? {} : record(options, 'options', code);
  const unknown = Object.keys(checked).find((key) => !['mode', 'expectedDocumentEpoch', 'expectedChangeSeq', 'boundaryId'].includes(key));
  if (unknown !== undefined) throw contractError(code, `options contains unknown field: ${unknown}`);
  const out = {};
  if (checked.mode !== undefined) {
    if (checked.mode !== 'apply' && checked.mode !== 'propose') throw contractError(code, 'options.mode must be apply or propose');
    out.mode = checked.mode;
  }
  if (checked.expectedDocumentEpoch !== undefined) {
    safeInteger(checked.expectedDocumentEpoch, 'options.expectedDocumentEpoch', 0, code);
    out.expectedDocumentEpoch = checked.expectedDocumentEpoch;
  }
  if (checked.expectedChangeSeq !== undefined) {
    safeInteger(checked.expectedChangeSeq, 'options.expectedChangeSeq', 0, code);
    out.expectedChangeSeq = checked.expectedChangeSeq;
  }
  if (checked.boundaryId !== undefined) {
    if (typeof checked.boundaryId !== 'string' || !BOUNDARY_ID.test(checked.boundaryId)) {
      throw contractError(code, 'options.boundaryId must be 1-64 letters, digits, _ or -');
    }
    out.boundaryId = checked.boundaryId;
  }
  return { name, input: input === undefined ? {} : input, options: out };
}

export function validateAgentToolList(value) {
  const code = 'INVALID_RESPONSE';
  if (!Array.isArray(value)) throw contractError(code, 'agent tool list must be an array');
  for (const entry of value) {
    const tool = record(entry, 'agent tool', code);
    exactKeys(tool, ['name', 'description', 'inputSchema', 'kind'], 'agent tool', code);
    string(tool.name, 'agent tool name', code);
    string(tool.description, 'agent tool description', code);
    record(tool.inputSchema, 'agent tool inputSchema', code);
    if (!AGENT_TOOL_KINDS.includes(tool.kind)) throw contractError(code, 'agent tool kind is invalid');
  }
  return value;
}

export function validateAgentToolResult(value) {
  const code = 'INVALID_RESPONSE';
  const result = record(value, 'agent tool result', code);
  if (result.schemaVersion !== 1) throw contractError(code, 'agent tool result schemaVersion must be 1');
  boolean(result.ok, 'agent tool result ok', code);
  boolean(result.isError, 'agent tool result isError', code);
  boolean(result.applied, 'agent tool result applied', code);
  string(result.content, 'agent tool result content', code);
  safeInteger(result.documentEpoch, 'agent tool result documentEpoch', 0, code);
  safeInteger(result.changeSeqBefore, 'agent tool result changeSeqBefore', 0, code);
  safeInteger(result.changeSeqAfter, 'agent tool result changeSeqAfter', 0, code);
  if (result.code !== undefined && !AGENT_TOOL_CODES.includes(result.code)) {
    throw contractError(code, 'agent tool result code is invalid');
  }
  if (result.proposal !== undefined) {
    const proposal = record(result.proposal, 'agent tool proposal', code);
    record(proposal.location, 'agent tool proposal location', code);
    for (const key of ['tool', 'prefix', 'removed', 'inserted', 'suffix']) {
      string(proposal[key], `agent tool proposal ${key}`, code);
    }
  }
  return result;
}

