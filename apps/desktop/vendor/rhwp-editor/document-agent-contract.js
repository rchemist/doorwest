const SHA256 = /^[0-9a-f]{64}$/;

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

function sha256(value, label, code) {
  if (typeof value !== 'string' || !SHA256.test(value)) {
    throw contractError(code, `${label} must be a lowercase SHA-256 hex digest`);
  }
}

function boolean(value, label, code) {
  if (typeof value !== 'boolean') throw contractError(code, `${label} must be boolean`);
}

export function assertCapability(transport, capability) {
  if (transport.supports(capability)) return;
  const error = new Error(`${capability} is not supported by this Studio`);
  error.code = 'CAPABILITY_UNSUPPORTED';
  throw error;
}

export function validateBodyParagraphTarget(value, code = 'INVALID_COMMAND') {
  const target = record(value, 'target', code);
  exactKeys(
    target,
    ['kind', 'section', 'paragraph', 'charOffset', 'length'],
    'target',
    code,
  );
  if (target.kind !== 'body_paragraph') {
    throw contractError(code, 'target.kind must be body_paragraph');
  }
  safeInteger(target.section, 'target.section', 0, code);
  safeInteger(target.paragraph, 'target.paragraph', 0, code);
  if (target.charOffset !== 0) throw contractError(code, 'target.charOffset must be 0');
  safeInteger(target.length, 'target.length', 0, code);
  if (target.length > 4000) throw contractError(code, 'target.length must be <= 4000');
  return target;
}

export function validateApplyTextCommand(value) {
  const code = 'INVALID_COMMAND';
  const command = record(value, 'command', code);
  exactKeys(command, [
    'schemaVersion', 'commandId', 'expectedDocumentEpoch', 'expectedChangeSeq',
    'expectedDocumentSha256', 'target', 'expectedBeforeSha256',
    'expectedFormatSha256', 'expectedAdjacentContextSha256', 'replacement',
  ], 'command', code);
  if (command.schemaVersion !== 1) throw contractError(code, 'command.schemaVersion must be 1');
  if (typeof command.commandId !== 'string'
      || command.commandId.length < 1 || command.commandId.length > 128) {
    throw contractError(code, 'command.commandId must be a string in 1..=128 characters');
  }
  safeInteger(command.expectedDocumentEpoch, 'command.expectedDocumentEpoch', 1, code);
  safeInteger(command.expectedChangeSeq, 'command.expectedChangeSeq', 0, code);
  sha256(command.expectedDocumentSha256, 'command.expectedDocumentSha256', code);
  validateBodyParagraphTarget(command.target, code);
  sha256(command.expectedBeforeSha256, 'command.expectedBeforeSha256', code);
  sha256(command.expectedFormatSha256, 'command.expectedFormatSha256', code);
  sha256(command.expectedAdjacentContextSha256, 'command.expectedAdjacentContextSha256', code);
  if (typeof command.replacement !== 'string'
      || Array.from(command.replacement).length > 4000) {
    throw contractError(code, 'command.replacement must be a string with at most 4000 characters');
  }
  if (/[\u0000-\u001f\u007f]/u.test(command.replacement)) {
    throw contractError(code, 'command.replacement must not contain control characters');
  }
  return command;
}

export function validateRevertTextCommand(value) {
  const code = 'INVALID_COMMAND';
  const command = record(value, 'command', code);
  exactKeys(command, [
    'schemaVersion', 'commandId', 'expectedDocumentEpoch', 'expectedChangeSeq',
    'expectedAfterDocumentSha256', 'expectedAfterSha256',
  ], 'command', code);
  if (command.schemaVersion !== 1) throw contractError(code, 'command.schemaVersion must be 1');
  if (typeof command.commandId !== 'string'
      || command.commandId.length < 1 || command.commandId.length > 128) {
    throw contractError(code, 'command.commandId must be a string in 1..=128 characters');
  }
  safeInteger(command.expectedDocumentEpoch, 'command.expectedDocumentEpoch', 1, code);
  safeInteger(command.expectedChangeSeq, 'command.expectedChangeSeq', 0, code);
  sha256(command.expectedAfterDocumentSha256, 'command.expectedAfterDocumentSha256', code);
  sha256(command.expectedAfterSha256, 'command.expectedAfterSha256', code);
  return command;
}

export function validateDocumentState(value) {
  const code = 'INVALID_RESPONSE';
  const state = record(value, 'document state', code);
  exactKeys(state, [
    'schemaVersion', 'format', 'documentEpoch', 'changeSeq', 'dirty', 'pageCount',
    'documentSha256',
  ], 'document state', code);
  if (state.schemaVersion !== 1) throw contractError(code, 'document state schemaVersion must be 1');
  if (state.format !== 'hwp' && state.format !== 'hwpx') {
    throw contractError(code, 'document state format must be hwp or hwpx');
  }
  safeInteger(state.documentEpoch, 'document state documentEpoch', 1, code);
  safeInteger(state.changeSeq, 'document state changeSeq', 0, code);
  boolean(state.dirty, 'document state dirty', code);
  safeInteger(state.pageCount, 'document state pageCount', 1, code);
  sha256(state.documentSha256, 'document state documentSha256', code);
  return state;
}

export function validateSelectionContext(value) {
  const code = 'INVALID_RESPONSE';
  const selection = record(value, 'selection context', code);
  exactKeys(selection, [
    'schemaVersion', 'documentEpoch', 'changeSeq', 'page', 'editable', 'collapsed',
    'target', 'selectedTextSha256',
  ], 'selection context', code);
  if (selection.schemaVersion !== 1) {
    throw contractError(code, 'selection context schemaVersion must be 1');
  }
  safeInteger(selection.documentEpoch, 'selection context documentEpoch', 1, code);
  safeInteger(selection.changeSeq, 'selection context changeSeq', 0, code);
  safeInteger(selection.page, 'selection context page', 1, code);
  boolean(selection.editable, 'selection context editable', code);
  boolean(selection.collapsed, 'selection context collapsed', code);
  if (selection.target !== null) validateBodyParagraphTarget(selection.target, code);
  if (selection.selectedTextSha256 !== null) {
    sha256(selection.selectedTextSha256, 'selection context selectedTextSha256', code);
  }
  return selection;
}

export function validateTextCommandReceipt(value) {
  const code = 'INVALID_RESPONSE';
  const receipt = record(value, 'text command receipt', code);
  exactKeys(receipt, [
    'schemaVersion', 'commandId', 'operation', 'documentEpoch', 'beforeChangeSeq',
    'afterChangeSeq', 'beforeDocumentSha256', 'afterDocumentSha256',
    'beforeTextSha256', 'afterTextSha256', 'formatSha256',
    'adjacentContextSha256', 'pageCountBefore', 'pageCountAfter', 'target',
  ], 'text command receipt', code);
  if (receipt.schemaVersion !== 1) throw contractError(code, 'receipt.schemaVersion must be 1');
  if (typeof receipt.commandId !== 'string'
      || receipt.commandId.length < 1 || receipt.commandId.length > 128) {
    throw contractError(code, 'receipt.commandId is invalid');
  }
  if (receipt.operation !== 'apply' && receipt.operation !== 'revert') {
    throw contractError(code, 'receipt.operation is invalid');
  }
  safeInteger(receipt.documentEpoch, 'receipt.documentEpoch', 1, code);
  safeInteger(receipt.beforeChangeSeq, 'receipt.beforeChangeSeq', 0, code);
  safeInteger(receipt.afterChangeSeq, 'receipt.afterChangeSeq', 1, code);
  if (receipt.afterChangeSeq !== receipt.beforeChangeSeq + 1) {
    throw contractError(code, 'receipt change sequence is invalid');
  }
  for (const key of [
    'beforeDocumentSha256', 'afterDocumentSha256', 'beforeTextSha256',
    'afterTextSha256', 'formatSha256', 'adjacentContextSha256',
  ]) sha256(receipt[key], `receipt.${key}`, code);
  safeInteger(receipt.pageCountBefore, 'receipt.pageCountBefore', 1, code);
  safeInteger(receipt.pageCountAfter, 'receipt.pageCountAfter', 1, code);
  validateBodyParagraphTarget(receipt.target, code);
  return receipt;
}

export function validateFocusTargetResult(value) {
  const code = 'INVALID_RESPONSE';
  const result = record(value, 'focus target result', code);
  exactKeys(result, ['focused', 'page'], 'focus target result', code);
  boolean(result.focused, 'focus target result focused', code);
  safeInteger(result.page, 'focus target result page', 1, code);
  return result;
}

export function validateDocumentChangedEvent(value) {
  const code = 'INVALID_RESPONSE';
  const event = record(value, 'document changed event', code);
  exactKeys(event, [
    'schemaVersion', 'reason', 'documentEpoch', 'changeSeq', 'commandId',
  ], 'document changed event', code);
  if (event.schemaVersion !== 1) {
    throw contractError(code, 'document changed event schemaVersion must be 1');
  }
  if (event.reason !== 'agent_apply' && event.reason !== 'agent_revert') {
    throw contractError(code, 'document changed event reason is invalid');
  }
  safeInteger(event.documentEpoch, 'document changed event documentEpoch', 1, code);
  safeInteger(event.changeSeq, 'document changed event changeSeq', 1, code);
  if (typeof event.commandId !== 'string'
      || event.commandId.length < 1 || event.commandId.length > 128) {
    throw contractError(code, 'document changed event commandId is invalid');
  }
  return event;
}

/** 누름틀 진입·이탈 이벤트(`field-focus-events-v1`). 밖이면 `{schemaVersion, inField:false}` 만 온다. */
export function validateFieldChangedEvent(value) {
  const code = 'INVALID_RESPONSE';
  const event = record(value, 'field changed event', code);
  if (event.schemaVersion !== 1) {
    throw contractError(code, 'field changed event schemaVersion must be 1');
  }
  if (event.inField === false) {
    exactKeys(event, ['schemaVersion', 'inField'], 'field changed event', code);
    return event;
  }
  if (event.inField !== true) throw contractError(code, 'field changed event inField is invalid');
  exactKeys(event, [
    'schemaVersion', 'inField', 'fieldId', 'fieldType', 'name', 'guide',
  ], 'field changed event', code);
  safeInteger(event.fieldId, 'field changed event fieldId', 0, code);
  for (const key of ['fieldType', 'name', 'guide']) {
    if (typeof event[key] !== 'string') {
      throw contractError(code, `field changed event ${key} must be a string`);
    }
  }
  return event;
}

/**
 * 사람 편집을 포함한 변경 이벤트(`content-change-events-v1`). 디바운스(≤250ms) 뒤 마지막
 * 상태를 실어 온다 — reason 은 user-edit·agent-edit·host-save·document-load 뿐이다.
 */
export function validateContentChangedEvent(value) {
  const code = 'INVALID_RESPONSE';
  const event = record(value, 'content changed event', code);
  exactKeys(event, ['schemaVersion', 'reason', 'documentEpoch', 'changeSeq', 'dirty'],
    'content changed event', code);
  if (event.schemaVersion !== 1) {
    throw contractError(code, 'content changed event schemaVersion must be 1');
  }
  const reasons = ['user-edit', 'agent-edit', 'host-save', 'document-load'];
  if (!reasons.includes(event.reason)) {
    throw contractError(code, 'content changed event reason is invalid');
  }
  safeInteger(event.documentEpoch, 'content changed event documentEpoch', 1, code);
  safeInteger(event.changeSeq, 'content changed event changeSeq', 0, code);
  boolean(event.dirty, 'content changed event dirty', code);
  return event;
}

/**
 * 캐럿 자리 서식 상태(`format-state-v1`). 글자 크기는 pt, 색은 `#RRGGBB`.
 * 문서가 없으면 hasDocument=false이고 나머지 값은 비어 있다.
 */
export function validateFormatState(value, code = 'INVALID_RESPONSE') {
  const state = record(value, 'format state', code);
  exactKeys(state, [
    'schemaVersion', 'hasDocument', 'bold', 'italic', 'underline', 'strikethrough',
    'styleName', 'fontFamily', 'fontSizePt', 'textColor', 'highlightColor',
    'align', 'lineSpacing', 'bullet', 'numbering',
  ], 'format state', code);
  if (state.schemaVersion !== 1) {
    throw contractError(code, 'format state schemaVersion must be 1');
  }
  boolean(state.hasDocument, 'format state hasDocument', code);
  for (const key of ['bold', 'italic', 'underline', 'strikethrough', 'bullet', 'numbering']) {
    boolean(state[key], `format state ${key}`, code);
  }
  if (state.styleName !== null && typeof state.styleName !== 'string') {
    throw contractError(code, 'format state styleName must be a string or null');
  }
  if (state.fontFamily !== null && typeof state.fontFamily !== 'string') {
    throw contractError(code, 'format state fontFamily must be a string or null');
  }
  if (state.fontSizePt !== null
      && (typeof state.fontSizePt !== 'number' || !Number.isFinite(state.fontSizePt))) {
    throw contractError(code, 'format state fontSizePt must be a finite number or null');
  }
  const colors = ['textColor', 'highlightColor'];
  for (const key of colors) {
    if (state[key] !== null
        && (typeof state[key] !== 'string' || !/^#[0-9a-fA-F]{6}$/.test(state[key]))) {
      throw contractError(code, `format state ${key} must be #RRGGBB or null`);
    }
  }
  const aligns = ['left', 'center', 'right', 'justify', 'distribute', 'split'];
  if (state.align !== null && !aligns.includes(state.align)) {
    throw contractError(code, 'format state align is invalid');
  }
  if (state.lineSpacing !== null
      && (typeof state.lineSpacing !== 'number' || !Number.isFinite(state.lineSpacing))) {
    throw contractError(code, 'format state lineSpacing must be a finite number or null');
  }
  return state;
}

/** 캐럿 자리 서식 변경 이벤트(`format-state-v1`). */
export function validateFormatChangedEvent(value) {
  const code = 'INVALID_RESPONSE';
  const event = record(value, 'format changed event', code);
  exactKeys(event, ['schemaVersion', 'state'], 'format changed event', code);
  if (event.schemaVersion !== 1) {
    throw contractError(code, 'format changed event schemaVersion must be 1');
  }
  validateFormatState(event.state, code);
  return event;
}

/** 쪽 이동 결과(`page-nav-v1`). */
export function validateGotoPageResult(value) {
  const code = 'INVALID_RESPONSE';
  const result = record(value, 'goto page result', code);
  exactKeys(result, ['moved'], 'goto page result', code);
  boolean(result.moved, 'goto page result moved', code);
  return result;
}

/** 보이는 쪽 변경 이벤트(`page-nav-v1`). page는 0부터, pageCount는 전체 쪽 수. */
export function validatePageChangedEvent(value) {
  const code = 'INVALID_RESPONSE';
  const event = record(value, 'page changed event', code);
  exactKeys(event, ['schemaVersion', 'page', 'pageCount'], 'page changed event', code);
  if (event.schemaVersion !== 1) {
    throw contractError(code, 'page changed event schemaVersion must be 1');
  }
  for (const key of ['page', 'pageCount']) {
    if (!Number.isSafeInteger(event[key]) || event[key] < 0) {
      throw contractError(code, `page changed event ${key} must be a non-negative integer`);
    }
  }
  return event;
}

/** 호스트가 대신 받은 단축키 이벤트(`host-shortcut-v1`). */
export function validateHostShortcutEvent(value) {
  const code = 'INVALID_RESPONSE';
  const event = record(value, 'host shortcut event', code);
  exactKeys(event, ['schemaVersion', 'commandId'], 'host shortcut event', code);
  if (event.schemaVersion !== 1) {
    throw contractError(code, 'host shortcut event schemaVersion must be 1');
  }
  if (typeof event.commandId !== 'string'
      || event.commandId.length < 1 || event.commandId.length > 128) {
    throw contractError(code, 'host shortcut event commandId is invalid');
  }
  return event;
}
