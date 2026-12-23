import {
  PASSWORD_SAVE_CAPABILITY,
  PasswordSaveError,
  isPasswordSaveMethod,
} from './password-save-contract.js';

const PROTOCOL_VERSION = 1;
const CAPABILITIES = [
  'transferable-array-buffer',
  'hml-export',
  'renderer-diagnostics-v1',
  'font-decision-trace-v1',
  'notify-saved-v1',
  'document-state-v1',
  'selection-context-v1',
  'document-agent-command-v1',
  'target-navigation-v1',
  'document-change-events-v1',
  'field-focus-events-v1',
  // 사람 편집을 포함한 변경 이벤트(documentChanged 처럼 SDK 가 아는 이벤트 capability 는
  // 기본 협상 목록에 두고, studio 쪽 생산자 유무는 studio main.ts 의 subscribe 옵션이 결정한다).
  'content-change-events-v1',
  // 캐럿 자리 서식 상태 조회·변경 알림(위와 같은 협상 모양).
  'format-state-v1',
  // 쪽 이동 요청·보이는 쪽 변경 알림(위와 같은 협상 모양).
  'page-nav-v1',
  // 내장 AI 도구 목록·실행.
  'agent-tools-v1',
  PASSWORD_SAVE_CAPABILITY,
];
/** 이벤트마다 협상돼야 하는 capability. 목록에 없는 이벤트는 버린다. */
const EVENT_CAPABILITIES = {
  documentChanged: 'document-change-events-v1',
  fieldChanged: 'field-focus-events-v1',
  contentChanged: 'content-change-events-v1',
  hostShortcut: 'host-shortcut-v1',
  formatChanged: 'format-state-v1',
  pageChanged: 'page-nav-v1',
};
/**
 * 호스트가 대신 받을 수 있는 커맨드 아이디 allowlist — studio 의
 * HOST_SHORTCUT_COMMAND_IDS 와 짝을 이룬다. 이 외의 값은 connect 전에 버린다.
 */
const HOST_SHORTCUT_IDS = new Set([
  'file:save',
  'file:save-as',
  'file:open',
  'file:print',
  'file:new-doc',
  'file:close',
]);
const LONG_RUNNING_METHODS = new Set([
  'loadFile', 'getFontDecisionTrace', 'exportHwp', 'exportHwpVerify', 'exportHwpx', 'exportHml',
  'exportPasswordProtectedDocument',
  // 긴 글을 한 번에 넣는 도구 호출은 10초를 넘길 수 있다.
  'agentTools.call',
]);
/**
 * trustedAppOrigin 옵션을 쓸 수 있는 studio URL 스킴. 기본 모드는 여전히 HTTP(S)만 받는다.
 * WKWebView 의 `tauri://localhost` 같은 non-special 스킴은 origin 직렬화가 "null" 이라
 * origin 문자열 비교가 불가능하므로, 이 모드에서는 origin 대신 source+nonce 로 검증한다.
 */
const TRUSTED_APP_PROTOCOLS = new Set(['tauri:', 'http:', 'https:']);
/** trusted nonce 를 studio URL fragment 에 실을 때 쓰는 마커. studio 의 protocol.ts 와 짝을 이룬다. */
export const TRUSTED_NONCE_PARAM = 'rhwp-trusted';

export function requestTimeoutFor(method, configuredTimeout) {
  if (configuredTimeout != null) return configuredTimeout;
  return LONG_RUNNING_METHODS.has(method) ? 60000 : 10000;
}

function sessionId() {
  const secureRandom = globalThis.crypto;
  if (typeof secureRandom?.randomUUID === 'function') return secureRandom.randomUUID();
  if (typeof secureRandom?.getRandomValues !== 'function') {
    throw new Error('Secure random generation is unavailable');
  }
  const bytes = secureRandom.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
}

/**
 * trusted-app 임베드 세션 묶음용 nonce. sessionId 와 같은 안전한 난수원으로 32 hex 를
 * 만든다 — randomUUID 의 하이픈을 쓰지 않는다(studio 가 fragment 에서 `[A-Za-z0-9]` 로
 *만 추출하므로 nonce 문자 집합은 영숫자로 유지한다).
 */
export function trustedEmbedNonce() {
  const secureRandom = globalThis.crypto;
  if (typeof secureRandom?.getRandomValues !== 'function') {
    throw new Error('Secure random generation is unavailable');
  }
  const bytes = secureRandom.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
}

/**
 * studio URL 의 fragment 끝에 `#rhwp-trusted=<nonce>` 를 붙인 URL을 만든다.
 * 기존 fragment 가 있으면 `&` 로 이어 붙인다(기존 hash 값을 지우지 않는다).
 */
export function withTrustedNonceFragment(studioUrl, nonce) {
  const url = new URL(studioUrl, globalThis.location?.href);
  const marker = `${TRUSTED_NONCE_PARAM}=${nonce}`;
  url.hash = url.hash ? `${url.hash}&${marker}` : marker;
  return url.href;
}

function copiedBinary(value) {
  if (value instanceof ArrayBuffer) return new Uint8Array(value).slice();
  if (ArrayBuffer.isView(value)) {
    return new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice();
  }
  return null;
}

function prepareParams(params) {
  const data = copiedBinary(params?.data);
  if (!data) return { params, transfer: [] };
  return { params: { ...params, data }, transfer: [data.buffer] };
}

function isResponseEnvelope(message, legacy, sessionId) {
  if (message?.type !== 'rhwp-response' || !Number.isSafeInteger(message.id)) return false;
  if (legacy) return true;
  if (message.version !== PROTOCOL_VERSION || message.sessionId !== sessionId) return false;
  const hasResult = Object.prototype.hasOwnProperty.call(message, 'result');
  const hasError = Object.prototype.hasOwnProperty.call(message, 'error');
  if (hasResult === hasError) return false;
  const expectedEnvelopeKeys = ['id', hasError ? 'error' : 'result', 'sessionId', 'type', 'version'].sort();
  const envelopeKeys = Object.keys(message).sort();
  if (envelopeKeys.length !== expectedEnvelopeKeys.length
      || envelopeKeys.some((key, index) => key !== expectedEnvelopeKeys[index])) return false;
  if (!hasError) return true;
  if (typeof message.error?.code !== 'string' || typeof message.error?.message !== 'string'
      || (message.error.recovered !== undefined && typeof message.error.recovered !== 'boolean')) {
    return false;
  }
  const allowedErrorKeys = ['code', 'message', 'recovered', 'supportedVersions'];
  return Object.keys(message.error).every(key => allowedErrorKeys.includes(key));
}

export class EditorTransport {
  constructor(iframe, studioUrl, options = {}) {
    this._iframe = iframe;
    const targetUrl = new URL(studioUrl, globalThis.location?.href);
    this._trusted = options.trustedAppOrigin === true;
    if (this._trusted) {
      if (!TRUSTED_APP_PROTOCOLS.has(targetUrl.protocol)) {
        throw new Error(`trustedAppOrigin requires a tauri:/HTTP(S) studioUrl, got ${targetUrl.protocol}`);
      }
      if (typeof options.trustedNonce !== 'string' || options.trustedNonce.length < 16) {
        throw new Error('trustedAppOrigin requires a trustedNonce of at least 16 characters');
      }
      this._nonce = options.trustedNonce;
    } else {
      if (targetUrl.protocol !== 'http:' && targetUrl.protocol !== 'https:') {
        throw new Error('studioUrl must use HTTP(S)');
      }
      this._nonce = null;
    }
    this._targetOrigin = targetUrl.origin;
    // opaque origin(non-special 스킴)은 origin 문자열 매칭이 불가능하다 — trusted 모드에서만
    // '*' 로 보내고, studio 쪽이 event.source + nonce 로 받는다. http(s) 는 종전대로 exact origin.
    this._postTargetOrigin = this._trusted && targetUrl.protocol !== 'http:' && targetUrl.protocol !== 'https:'
      ? '*'
      : this._targetOrigin;
    this._window = options.window || window;
    this._requestTimeoutMs = options.requestTimeoutMs;
    this._handshakeTimeoutMs = options.handshakeTimeoutMs ?? 1000;
    // host-shortcut-v1: 호스트가 대신 받을 수명주기 단축키. 하나라도 선언하면
    // capability 를 협상 목록에 얹고 connect 메시지로 studio 에 알린다.
    if (options.hostShortcuts !== undefined) {
      if (!Array.isArray(options.hostShortcuts)) {
        throw new TypeError('hostShortcuts must be an array of command ids');
      }
      const seen = new Set();
      const ids = [];
      for (const id of options.hostShortcuts) {
        if (typeof id !== 'string' || id.length < 1 || id.length > 128) {
          throw new TypeError('hostShortcuts entries must be strings in 1..=128 characters');
        }
        if (!HOST_SHORTCUT_IDS.has(id) || seen.has(id)) continue;
        seen.add(id);
        ids.push(id);
      }
      this._hostShortcuts = ids;
    } else {
      this._hostShortcuts = null;
    }
    this._capabilities = this._hostShortcuts?.length
      ? [...CAPABILITIES, 'host-shortcut-v1']
      : CAPABILITIES;
    this._sessionId = sessionId();
    this._nextId = 0;
    this._pending = new Map();
    this._listeners = new Map();
    this._port = null;
    this._peerCapabilities = new Set();
    this._legacy = false;
    this._destroyed = false;
    this._onLegacyMessage = (event) => this._handleLegacyMessage(event);
  }

  connect() {
    if (this._destroyed) return Promise.reject(new Error('Editor destroyed'));
    const channel = new MessageChannel();
    this._port = channel.port1;
    this._port.onmessage = (event) => this._handlePortMessage(event.data);
    this._port.start();
    return new Promise((resolve, reject) => {
      this._connectResolve = resolve;
      this._connectReject = reject;
      // trusted 모드는 legacy 폴백이 없다 — nonce echo가 오지 않으면 명시적으로 실패한다.
      this._connectTimer = setTimeout(() => {
        if (this._trusted) {
          this._rejectConnect(new Error('Trusted-app handshake timeout: studio did not echo the trusted nonce'));
          return;
        }
        this._useLegacy();
      }, this._handshakeTimeoutMs);
      const connectMessage = {
        type: 'rhwp-connect', version: PROTOCOL_VERSION, sessionId: this._sessionId,
        capabilities: this._capabilities,
      };
      if (this._trusted) connectMessage.nonce = this._nonce;
      if (this._hostShortcuts?.length) connectMessage.hostShortcuts = this._hostShortcuts;
      this._iframe.contentWindow.postMessage(connectMessage, this._postTargetOrigin, [channel.port2]);
    });
  }

  request(method, params = {}) {
    if (this._destroyed) return Promise.reject(new Error('Editor destroyed'));
    if (isPasswordSaveMethod(method) && (this._legacy || !this.supports(PASSWORD_SAVE_CAPABILITY))) {
      return Promise.reject(new PasswordSaveError('UNSUPPORTED_CAPABILITY'));
    }
    const id = ++this._nextId;
    const prepared = prepareParams(params);
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => {
        this._pending.delete(id);
        reject(new Error(`Request timeout: ${method}`));
      }, requestTimeoutFor(method, this._requestTimeoutMs));
      this._pending.set(id, { resolve, reject, timeout });
      try {
        this._send({
          type: 'rhwp-request', version: PROTOCOL_VERSION,
          sessionId: this._sessionId, id, method, params: prepared.params,
        }, prepared.transfer);
      } catch (error) {
        clearTimeout(timeout);
        this._pending.delete(id);
        reject(error);
      }
    });
  }

  supports(capability) {
    return this._peerCapabilities.has(capability);
  }

  on(event, listener) {
    if (this._destroyed) throw new Error('Editor destroyed');
    if (typeof event !== 'string' || typeof listener !== 'function') {
      throw new TypeError('event and listener are required');
    }
    if (!this._listeners.has(event)) this._listeners.set(event, new Set());
    this._listeners.get(event).add(listener);
    return () => this._listeners.get(event)?.delete(listener);
  }

  destroy() {
    if (this._destroyed) return;
    this._destroyed = true;
    clearTimeout(this._connectTimer);
    this._port && (this._port.onmessage = null);
    this._port?.close();
    this._rejectConnect(new Error('Editor destroyed'));
    this._window.removeEventListener('message', this._onLegacyMessage);
    for (const pending of this._pending.values()) {
      clearTimeout(pending.timeout);
      pending.reject(new Error('Editor destroyed'));
    }
    this._pending.clear();
    this._listeners.clear();
  }

  _send(message, transfer) {
    if (this._legacy) {
      const { version, sessionId: ignored, ...legacyMessage } = message;
      this._iframe.contentWindow.postMessage(legacyMessage, this._targetOrigin, transfer);
      return;
    }
    this._port.postMessage(message, transfer);
  }

  _handlePortMessage(message) {
    if (message?.type === 'rhwp-connected'
        && message.version === PROTOCOL_VERSION
        && message.sessionId === this._sessionId
        && Array.isArray(message.capabilities)
        && message.capabilities.includes('transferable-array-buffer')
        // trusted 모드는 MessageChannel handshake 에 nonce 되돌림을 요구한다 — 없거나 틀린
        // echo는 응답하지 않는다(handshake timeout이 실패로 마무리한다).
        && (!this._trusted || message.nonce === this._nonce)) {
      clearTimeout(this._connectTimer);
      this._peerCapabilities = new Set(message.capabilities);
      const resolve = this._connectResolve;
      this._connectResolve = null;
      this._connectReject = null;
      resolve?.();
      return;
    }
    if (message?.type === 'rhwp-event') {
      const keys = Object.keys(message).sort();
      const expectedKeys = ['event', 'payload', 'sessionId', 'type', 'version'];
      if (message.version !== PROTOCOL_VERSION
          || message.sessionId !== this._sessionId
          || keys.length !== expectedKeys.length
          || keys.some((key, index) => key !== expectedKeys[index])
          || typeof message.event !== 'string'
          || !Object.prototype.hasOwnProperty.call(EVENT_CAPABILITIES, message.event)
          || !this._peerCapabilities.has(EVENT_CAPABILITIES[message.event])) return;
      for (const listener of this._listeners.get(message.event) || []) {
        try { listener(message.payload); } catch { /* 한 listener가 다른 listener를 막지 않는다. */ }
      }
      return;
    }
    if (message?.type === 'rhwp-connect-error'
        && message.version === PROTOCOL_VERSION
        && message.sessionId === this._sessionId
        && typeof message.error?.message === 'string') {
      const error = new Error(message.error.message);
      error.code = message.error.code;
      error.supportedVersions = message.error.supportedVersions;
      this._rejectConnect(error);
      return;
    }
    this._handleResponse(message);
  }

  _handleLegacyMessage(event) {
    if (event.source !== this._iframe.contentWindow || event.origin !== this._targetOrigin) return;
    this._handleResponse(event.data, true);
  }

  _handleResponse(message, legacy = false) {
    if (legacy) {
      if (!isResponseEnvelope(message, true, this._sessionId)) return;
    } else if (message?.type !== 'rhwp-response'
        || !Number.isSafeInteger(message.id)
        || message.sessionId !== this._sessionId) {
      return;
    }
    const pending = this._pending.get(message.id);
    if (!pending) return;
    if (!legacy && Number.isSafeInteger(message.version)
        && message.version !== PROTOCOL_VERSION) {
      this._rejectPendingResponse(message.id, pending, 'UNSUPPORTED_VERSION',
        `Unsupported embed protocol version: ${message.version}`, [PROTOCOL_VERSION]);
      return;
    }
    if (!isResponseEnvelope(message, legacy, this._sessionId)) {
      setTimeout(() => this._rejectPendingResponse(
        message.id, pending, 'INVALID_RESPONSE', 'Invalid response envelope',
      ), 0);
      return;
    }
    this._pending.delete(message.id);
    clearTimeout(pending.timeout);
    if (message.error) {
      const error = new Error(message.error.message || message.error);
      if (message.error.code) error.code = message.error.code;
      if (typeof message.error.recovered === 'boolean') error.recovered = message.error.recovered;
      pending.reject(error);
    }
    else pending.resolve(message.result);
  }

  _rejectPendingResponse(id, pending, code, message, supportedVersions) {
    if (this._pending.get(id) !== pending) return;
    this._pending.delete(id);
    clearTimeout(pending.timeout);
    const error = new Error(message);
    error.code = code;
    if (supportedVersions) error.supportedVersions = supportedVersions;
    pending.reject(error);
  }

  _rejectConnect(error) {
    if (!this._connectReject) return;
    clearTimeout(this._connectTimer);
    this._port && (this._port.onmessage = null);
    this._port?.close();
    this._port = null;
    const reject = this._connectReject;
    this._connectResolve = null;
    this._connectReject = null;
    reject(error);
  }

  _useLegacy() {
    if (this._destroyed || !this._connectResolve || this._trusted) return;
    this._port && (this._port.onmessage = null);
    this._port?.close();
    this._port = null;
    this._legacy = true;
    this._peerCapabilities.clear();
    this._window.addEventListener('message', this._onLegacyMessage);
    const resolve = this._connectResolve;
    this._connectResolve = null;
    this._connectReject = null;
    resolve();
  }
}
