/**
 * @rhwp/editor — HWP 에디터 웹 컴포넌트
 */

export interface EditorOptions {
  /** rhwp-studio HTTP(S) URL. file:, data:, browser extension 등 opaque origin은 지원하지 않음 */
  studioUrl?: string;
  /**
   * 같은 앱 번들에서 서브되는 studio를 커스텀 스킴 origin(예: Tauri WKWebView의
   * tauri://localhost)으로 심을 때만 true. 이때 studioUrl 스킴은 tauri:/HTTP(S)만 허용된다.
   * non-special 스킴은 origin 직렬화가 "null"이라 origin 검증 대신 안전한 난수 nonce로
   * 세션을 묶는다 — nonce는 iframe URL fragment(#rhwp-trusted=…)와 첫 connect 메시지에
   * 함께 실려 가고, studio가 MessageChannel handshake(rhwp-connected)에 되돌려 보내는 것을
   * SDK가 확인한 뒤 port로만 통신한다. trusted 모드에서는 legacy 폴백이 없다.
   * 호스트와 studio가 다른 출처일 수 있는 웹 호스팅 임베드에서는 켜지 않는다.
   */
  trustedAppOrigin?: boolean;
  /** 문서 단위 renderer 요청. 기본값은 canvas2d이며 auto/CanvasKit 명시 선택도 지원함 */
  renderer?: 'auto' | 'canvas2d' | 'canvaskit';
  /** iframe 너비 (기본: '100%') */
  width?: string;
  /** iframe 높이 (기본: '100%') */
  height?: string;
  /** 모든 method 요청 제한 시간 override(ms, 기본: 일반 10000, load/trace/export 60000) */
  requestTimeoutMs?: number;
  /** v1 협상 제한 시간(ms, 기본: 1000) */
  handshakeTimeoutMs?: number;
  /**
   * 호스트가 대신 받을 수명주기 단축키(`host-shortcut-v1`). studio 단축키 맵이 만드는
   * 파일 아이디와 호스트 전용 `file:close` 에서 고른다. 선언한 단축키는 studio의 모든
   * 키보드 경로에서(문서 로드 전·한글 IME 키 포함) preventDefault 되고 studio 자체
   * 커맨드 대신 `onHostShortcut` 이벤트로 온다. 허용값:
   * `file:save` | `file:save-as` | `file:open` | `file:print` | `file:new-doc` | `file:close`
   *
   * 선언하면 createEditor가 studio URL에 `chrome=embed` 를 얹는다(호스트가 chrome
   * 파라미터를 이미 명시했으면 그대로 둔다) — 단축키 라우터와 콘텐츠 변경 이벤트
   * 생산자(`onContentChanged`)는 studio embed 프로파일에서만 심긴다.
   */
  hostShortcuts?: string[];
}

export interface LoadResult {
  pageCount: number;
}

export interface HwpVerifyResult {
  /** 직렬화된 HWP 바이트 수 */
  bytesLen: number;
  /** 직렬화 직전 페이지 수 */
  pageCountBefore: number;
  /** 자기 재로드 후 페이지 수 (recovered === true 일 때 의미 있음) */
  pageCountAfter: number;
  /** 자기 재로드 성공 여부 */
  recovered: boolean;
}

export interface HmlSaveBlocker {
  code: string;
  xmlPath: string;
  message: string;
  preserved: false;
}

export interface HmlSaveState {
  sourceFormat: string;
  hmlSavable: boolean;
  blockers: HmlSaveBlocker[];
}

export interface CanvasKitRendererDiagnostics {
  mode: 'default' | 'compat';
  surfacePreference: 'auto' | 'webgpu' | 'webgl' | 'software';
  surfaceBackend: 'default' | 'software' | null;
  surfaceFallbackReason: string | null;
  lastRenderCompleted: boolean;
  lastUnsupportedOps: string[];
  lastExpectedUnsupportedOps: string[];
  lastUnexpectedUnsupportedOps: string[];
  lastRenderError: string | null;
  passesRuntimeReadinessGate: boolean;
  readinessBlockers: Array<'renderNotCompleted' | 'renderError' | 'unexpectedUnsupportedOps' | 'localFontsPending'>;
  hiddenCanvas2dOverlayUsed: false;
  lastRenderDurationMs: number | null;
  renderCount: number;
  imageCacheEntries: number;
  imageCacheLimit: number;
  imageCachePixels: number;
  imageCachePixelLimit: number;
  imageCacheHits: number;
  imageCacheMisses: number;
  imageCacheEvictions: number;
  localTypefaceCount: number;
  localTypefaceLoadFailureCount: number;
  localTypefacePendingCount: number;
  bundledTypefaceCount: number;
  bundledTypefaceLoadFailureCount: number;
}

export interface CanvasKitDocumentPreflightV1 {
  schemaVersion: 1;
  mode: 'default' | 'compat';
  profile: 'fastPreview' | 'screen' | 'print' | 'highQuality';
  status: 'eligible' | 'ineligible' | 'incomplete';
  eligible: boolean;
  complete: boolean;
  pageCount: number;
  scannedPages: number;
  scannedWorkUnits: number;
  limits: {
    maxPages: number;
    maxWorkUnits: number;
    maxBlockers: number;
    maxRequiredFontFamilies: number;
  };
  summary: {
    totalItems: number;
    directItems: number;
    directRequiredItems: number;
    compatOverlayItems: number;
    textFallbackItems: number;
    unsupportedItems: number;
    hiddenOverlayViolations: number;
  };
  blockers: Array<{ pageIndex: number; code: string; opType?: string; detail?: string }>;
  requiredFontFamilies: string[];
  capabilityDigest: string;
}

export interface RendererSelectionV1 {
  schemaVersion: 1;
  request: { backend: 'auto' | 'canvas2d' | 'canvaskit'; source: 'default' | 'url'; requested?: string; unsupportedReason?: string };
  requestedBackend: 'auto' | 'canvas2d' | 'canvaskit';
  effectiveBackend: 'canvas2d' | 'canvaskit';
  selectionReason: string;
  fallbackReason: string | null;
  documentRevision: number;
  resourceGeneration: number;
  renderProfile: 'fastPreview' | 'screen' | 'print' | 'highQuality';
  documentDigest: string | null;
  decisionKey: string;
  preflight: CanvasKitDocumentPreflightV1 | null;
  initializationError: string | null;
  selectionError: string | null;
}

export interface RendererDiagnosticsV1 {
  schemaVersion: 1;
  request: {
    /** Legacy v1 request snapshot. Automatic intent is exposed additively through selection. */
    backend: { backend: 'canvas2d' | 'canvaskit'; source: 'default' | 'url'; requested?: string; unsupportedReason?: string };
    canvaskitMode: { mode: 'default' | 'compat'; source: 'default' | 'storage' | 'url'; requested?: string; unsupportedReason?: string };
    canvaskitSurface: { preference: 'auto' | 'webgpu' | 'webgl' | 'software'; requested: string; unsupportedReason?: string };
    renderProfile: 'fastPreview' | 'screen' | 'print' | 'highQuality';
  } | null;
  initialized: boolean;
  initializationError: string | null;
  effectiveBackend: 'canvas2d' | 'canvaskit' | null;
  backendFallbackReason: string | null;
  /** Added additively to renderer-diagnostics-v1; older Studio builds may omit it. */
  selection?: RendererSelectionV1 | null;
  page: { index: number; canvaskit: CanvasKitRendererDiagnostics | null };
}

export interface FontDecisionTraceBackendV1 {
  status: string;
  certainty: 'observed' | 'resolved' | 'planned' | 'notObserved' | 'unsupported';
  requested: string | null;
  candidates: string[];
  resolved: string | null;
  source: string | null;
  capabilities: string[];
  failures: string[];
}

export interface FontDecisionTraceV1 {
  schemaVersion: 1;
  status: 'complete' | 'truncated' | 'unsupported' | 'failed';
  scope: {
    pageIndex: number;
    requestedLimits: { maxCharacters: number };
    appliedLimits: { maxCharacters: number };
  };
  counts: {
    runsSeen: number;
    charactersSeen: number;
    recordsEmitted: number;
    recordsOmitted: number | null;
  };
  records: Array<{
    recordId: string;
    source: { character: string; codePoint: number; [key: string]: unknown };
    document: { face: string | null; altType: number | null; languageSlot: number | null; [key: string]: unknown };
    layoutName: { normalizedFace: string | null; cssFamilyChain: string[]; [key: string]: unknown };
    layoutMetric: Record<string, unknown>;
    paint: {
      native: FontDecisionTraceBackendV1;
      canvas2d: FontDecisionTraceBackendV1;
      canvaskit: FontDecisionTraceBackendV1;
    };
    provenance: Array<Record<string, unknown>>;
    oracle: Record<string, unknown>;
  }>;
  backendSummary: Record<string, { status: string; reasons: string[] }>;
  reasons: Array<{ code: string; detail: string | null }>;
  layoutHash: { algorithm: 'sha256'; value: string | null };
  normalizedHash: { algorithm: 'sha256'; value: string | null };
}

export interface FontDecisionTraceOptions {
  maxCharacters?: number;
}

export interface LoadFileOptions {
  /** 미저장 변경 확인 없이 문서 교체 */
  skipUnsavedGuard?: boolean;
  /**
   * 로드 후 안내창(HWPX 검증, 로컬 글꼴 감지) 없이 열기.
   * 임베드 환경에서 안내창의 사용자 선택을 기다리느라 loadFile 응답이
   * 지연/교착되는 것을 방지한다. 기본값은 true이며, 안내창을 표시하려면
   * false를 명시한다.
   */
  suppressDialogs?: boolean;
}

export interface RhwpBodyParagraphTargetV1 {
  kind: 'body_paragraph';
  section: number;
  paragraph: number;
  charOffset: 0;
  length: number;
}

export interface RhwpDocumentStateV1 {
  schemaVersion: 1;
  format: 'hwp' | 'hwpx';
  documentEpoch: number;
  changeSeq: number;
  dirty: boolean;
  pageCount: number;
  documentSha256: string;
}

export interface RhwpSelectionContextV1 {
  schemaVersion: 1;
  documentEpoch: number;
  changeSeq: number;
  /** 1부터 시작하는 UI 페이지 번호 */
  page: number;
  editable: boolean;
  collapsed: boolean;
  target: RhwpBodyParagraphTargetV1 | null;
  selectedTextSha256: string | null;
}

export interface RhwpApplyTextCommandV1 {
  schemaVersion: 1;
  commandId: string;
  expectedDocumentEpoch: number;
  expectedChangeSeq: number;
  expectedDocumentSha256: string;
  target: RhwpBodyParagraphTargetV1;
  expectedBeforeSha256: string;
  expectedFormatSha256: string;
  expectedAdjacentContextSha256: string;
  replacement: string;
}

export interface RhwpRevertTextCommandV1 {
  schemaVersion: 1;
  commandId: string;
  expectedDocumentEpoch: number;
  expectedChangeSeq: number;
  expectedAfterDocumentSha256: string;
  expectedAfterSha256: string;
}

export interface RhwpTextCommandReceiptV1 {
  schemaVersion: 1;
  commandId: string;
  operation: 'apply' | 'revert';
  documentEpoch: number;
  beforeChangeSeq: number;
  afterChangeSeq: number;
  beforeDocumentSha256: string;
  afterDocumentSha256: string;
  beforeTextSha256: string;
  afterTextSha256: string;
  formatSha256: string;
  adjacentContextSha256: string;
  pageCountBefore: number;
  pageCountAfter: number;
  target: RhwpBodyParagraphTargetV1;
}

export interface RhwpDocumentChangedEventV1 {
  schemaVersion: 1;
  reason: 'agent_apply' | 'agent_revert';
  documentEpoch: number;
  changeSeq: number;
  commandId: string;
}

/**
 * 사람 편집을 포함한 변경 이벤트(`content-change-events-v1`). studio 안의 모든 변경 경로와
 * 저장 상태 초기화가 250ms 스로틀로 합쳐져 마지막 상태를 실어 온다
 */
export interface RhwpContentChangedEventV1 {
  schemaVersion: 1;
  reason: 'user-edit' | 'agent-edit' | 'host-save' | 'document-load';
  documentEpoch: number;
  changeSeq: number;
  dirty: boolean;
}

/** `agent-tools-v1` 도구 정의. `inputSchema` 는 JSON Schema 입니다 */
export interface RhwpAgentToolDefV1 {
  name: string;
  description: string;
  inputSchema: object;
  kind: 'read' | 'write' | 'command';
}

export interface RhwpAgentToolCallOptionsV1 {
  /** 기본 `'apply'`. `'propose'` 는 제안만 만들고 문서를 바꾸지 않습니다 */
  mode?: 'apply' | 'propose';
  /** write·command 도구: 열린 문서의 documentEpoch 가 다르면(다시 열었거나 바꾼 경우) `STALE` */
  expectedDocumentEpoch?: number;
  /** write·command 도구: 문서의 changeSeq 가 다르면 `STALE` 로 거절합니다 */
  expectedChangeSeq?: number;
  /** `<document_content id=…>` 경계 id. 없으면 studio 가 만듭니다 */
  boundaryId?: string;
}

export interface RhwpAgentToolProposalV1 {
  tool: string;
  location: object;
  prefix: string;
  removed: string;
  inserted: string;
  suffix: string;
  format?: object;
  note?: string;
}

export interface RhwpAgentToolResultV1 {
  schemaVersion: 1;
  ok: boolean;
  /** 내장 대화가 모델에 주는 글 그대로 */
  content: string;
  isError: boolean;
  code?: 'REFUSED' | 'STALE' | 'NO_DOCUMENT' | 'UNKNOWN_TOOL' | 'INVALID_INPUT' | 'FAILED';
  /** write 도구와 `run_command` */
  proposal?: RhwpAgentToolProposalV1;
  applied: boolean;
  /** 열린 문서의 세대. 문서를 열 때마다 바뀌고 changeSeq 는 0 부터 다시 셉니다. 문서가 없으면 0 */
  documentEpoch: number;
  changeSeqBefore: number;
  changeSeqAfter: number;
}

/** 호스트가 대신 받은 단축키 이벤트(`host-shortcut-v1`) */
export interface RhwpHostShortcutEvent {
  schemaVersion: 1;
  commandId: string;
}

/** 문단 맞춤(`format-state-v1`) */
export type RhwpFormatAlignV1 = 'left' | 'center' | 'right' | 'justify' | 'distribute' | 'split';

/**
 * 캐럿 자리 서식 상태(`format-state-v1`). 서식 막대 표시용: 굵기·기울임·밑줄·취소선,
 * 문단 스타일 이름, 글꼴 이름, 글자 크기(pt), 글자색·형광펜색(`#RRGGBB`), 문단 맞춤·줄 간격, 글머리표·번호.
 * 문서가 없으면 hasDocument=false이고 나머지 값은 비어 있다
 */
export interface RhwpFormatStateV1 {
  schemaVersion: 1;
  hasDocument: boolean;
  bold: boolean;
  italic: boolean;
  underline: boolean;
  strikethrough: boolean;
  /** 캐럿 문단의 스타일 이름(예: 바탕글) */
  styleName: string | null;
  fontFamily: string | null;
  fontSizePt: number | null;
  textColor: string | null;
  highlightColor: string | null;
  align: RhwpFormatAlignV1 | null;
  lineSpacing: number | null;
  bullet: boolean;
  numbering: boolean;
}

/** 캐럿 자리 서식 변경 이벤트(`format-state-v1`) */
export interface RhwpFormatChangedEventV1 {
  schemaVersion: 1;
  state: RhwpFormatStateV1;
}

/** 보이는 쪽 변경(`page-nav-v1`). page는 0부터 */
export interface RhwpPageChangedEventV1 {
  schemaVersion: 1;
  page: number;
  pageCount: number;
}

/** 누름틀 진입·이탈 이벤트(`field-focus-events-v1`). 밖으로 나오면 `inField:false` 만 온다 */
export type RhwpFieldChangedEventV1 =
  | { schemaVersion: 1; inField: false }
  | {
    schemaVersion: 1;
    inField: true;
    fieldId: number;
    /** 예: `clickhere` */
    fieldType: string;
    /** 필드 이름(「누름틀 고치기」의 이름). 없으면 빈 문자열 */
    name: string;
    /** 안내문 */
    guide: string;
  };

export interface RhwpDocumentAgentError extends Error {
  code: string;
  /** TRANSACTION_FAILED/RENDER_FAILED에서 snapshot 복구 성공 여부 */
  recovered?: boolean;
}

export type PasswordSaveFormat = 'hwp' | 'hwpx';
export type SaveProtection = 'plain' | 'password-protected';

export interface SaveProtectionState {
  schemaVersion: 1;
  persistedProtection: SaveProtection;
  requiresPasswordForSave: boolean;
  loadedFormat: 'hwp3' | 'hwp5' | 'hwpx';
  documentEpoch: number;
  changeSeq: number;
}

export interface PasswordProtectedDocumentRequest {
  schemaVersion: 1;
  format: PasswordSaveFormat;
  password: string;
  expectedDocumentEpoch: number;
  expectedChangeSeq: number;
}

export interface PasswordSaveContentLossReport {
  schemaVersion: 1;
  outputFormat: PasswordSaveFormat;
  count: number;
  losses: Array<{
    code: 'binaryContentEmptied' | 'controlOmitted' | 'metadataReduced';
    subject: 'binaryData' | 'control' | 'fieldParameters' | 'reviewHistory';
    path: string;
    reason: 'resourceReadFailedOrLimitExceeded' | 'storedCompressionMismatch'
      | 'rawPassthroughUnavailable' | 'unsupportedByOutputFormat';
    resourceId?: number;
  }>;
}

export interface HostSaveAcknowledgment {
  schemaVersion: 1;
  exportId: string;
  documentEpoch: number;
  changeSeq: number;
  format: PasswordSaveFormat;
  protection: 'password-protected';
  fileName?: string;
}

export interface PasswordProtectedDocumentExport extends Omit<HostSaveAcknowledgment, 'fileName'> {
  bytes: Uint8Array;
  byteCount: number;
  contentLoss: PasswordSaveContentLossReport;
}

export interface HostSaveResult {
  ok: true;
  wasDirty: boolean;
}

export declare class RhwpEditor {
  private constructor();
  /** HWP 파일을 로드합니다 */
  loadFile(data: ArrayBuffer | Uint8Array, fileName?: string, options?: LoadFileOptions): Promise<LoadResult>;
  /** 현재 문서의 페이지 수를 반환합니다 */
  pageCount(): Promise<number>;
  /** 특정 페이지를 SVG 문자열로 렌더링합니다. `profile: 'print'` 는 편집 화면 전용 요소를 뺀 인쇄용 SVG 입니다 */
  getPageSvg(page?: number, options?: { profile?: 'fastPreview' | 'screen' | 'print' | 'highQuality' }): Promise<string>;
  /** 선택된 renderer와 페이지별 readiness 진단을 반환합니다 */
  getRendererDiagnostics(page?: number): Promise<RendererDiagnosticsV1>;
  /** 현재 snapshot만 읽는 bounded font 결정 계보를 반환합니다 */
  getFontDecisionTrace(page?: number, options?: FontDecisionTraceOptions): Promise<FontDecisionTraceV1>;
  /** 현재 문서를 HWP 바이너리로 내보냅니다 */
  exportHwp(): Promise<Uint8Array>;
  /** 현재 문서를 HWPX(ZIP+XML) 바이너리로 내보냅니다 */
  exportHwpx(): Promise<Uint8Array>;
  /** 현재 문서를 HML(XML) 바이너리로 내보냅니다 */
  exportHml(): Promise<Uint8Array>;
  /** 현재 문서의 HML 저장 가능 여부와 blocker를 반환합니다 */
  getHmlSaveState(): Promise<HmlSaveState>;
  /** HWP 직렬화 + 자기 재로드 검증 메타데이터 (#178) */
  exportHwpVerify(): Promise<HwpVerifyResult>;
  /**
   * 내보내기 바이트의 영속화(업로드/핸드오프) 완료를 스튜디오에 통지합니다 (#2660).
   * dirty 해제 + 자동복구 draft 삭제 완료 후 resolve — resolve 이후 창을 닫아도 안전.
   * 업로드 실패 시에는 호출하지 마세요(백업 draft 보존).
   * 스튜디오가 notify-saved-v1 capability를 광고하지 않으면 요청 없이 실패합니다.
   */
  notifySaved(fileName?: string): Promise<{ ok: true; wasDirty: boolean }>;
  getSaveProtectionState(): Promise<SaveProtectionState>;
  exportPasswordProtectedDocument(request: PasswordProtectedDocumentRequest): Promise<PasswordProtectedDocumentExport>;
  /** Acknowledge this exact export only after the host's durable write succeeds. */
  acknowledgeHostSave(request: HostSaveAcknowledgment): Promise<HostSaveResult>;
  /** 현재 문서의 에이전트 명령 fence와 SHA-256 상태 */
  getDocumentState(): Promise<RhwpDocumentStateV1>;
  /** 현재 캐럿/선택의 exact body paragraph 컨텍스트 */
  getSelectionContext(): Promise<RhwpSelectionContextV1>;
  /** exact preimage fence를 검증하고 문단 전체를 한 트랜잭션으로 교체 */
  applyTextCommand(command: RhwpApplyTextCommandV1): Promise<RhwpTextCommandReceiptV1>;
  /** 가장 최근에 성공한 exact command를 한 트랜잭션으로 되돌림 */
  revertTextCommand(command: RhwpRevertTextCommandV1): Promise<RhwpTextCommandReceiptV1>;
  /** exact body paragraph target으로 캐럿과 뷰포트 이동 */
  focusTarget(target: RhwpBodyParagraphTargetV1): Promise<{ focused: boolean; page: number }>;
  /** agent apply/revert가 commit된 뒤 strict v1 변경 이벤트 구독 */
  onDocumentChanged(listener: (event: RhwpDocumentChangedEventV1) => void): () => void;
  /**
   * 캐럿이 누름틀에 들어가거나 다른 누름틀로 옮기거나 나올 때 구독. 같은 누름틀 안의 이동은
   * 다시 알리지 않는다. 스튜디오가 field-focus-events-v1 을 광고하지 않으면 던진다
   */
  onFieldChanged(listener: (event: RhwpFieldChangedEventV1) => void): () => void;
  /**
   * 사람 편집을 포함한 문서 변경 구독(`content-change-events-v1`). 타이핑·되돌리기/다시
   * 실행·대화상자 적용·에이전트 변경과 저장 상태 초기화가 250ms 스로틀로 온다. 같은 문서 안의
   * 같은 changeSeq 반복도 유효하다. 스튜디오가 광고하지 않으면 던진다. 생산자는 studio
   * embed 프로파일(`chrome=embed`, hostShortcuts 선언 시 자동)에서만 심긴다
   */
  onContentChanged(listener: (event: RhwpContentChangedEventV1) => void): () => void;
  /**
   * `hostShortcuts` 옵션으로 선언한 단축키가 studio 안에서 눌렸을 때 구독
   * (`host-shortcut-v1`). studio는 preventDefault 후 자체 커맨드 대신 이 이벤트를 보낸다.
   * 스튜디오가 광고하지 않으면 던진다
   */
  onHostShortcut(listener: (event: RhwpHostShortcutEvent) => void): () => void;
  /** 캐럿 자리 서식 상태 조회(`format-state-v1`). 문서가 없으면 hasDocument=false */
  getFormatState(): Promise<RhwpFormatStateV1>;
  /**
   * 캐럿 자리 서식 변경 구독(`format-state-v1`). studio 자체 툴바가 보는 발화와 같은
   * 자리에서 `{ schemaVersion: 1, state }` 로 온다. 생산자는 embed 프로파일에서만 심긴다
   */
  onFormatChanged(listener: (event: RhwpFormatChangedEventV1) => void): () => void;
  /** 쪽 이동(`page-nav-v1`). page는 0부터, 없는 쪽이거나 문서가 없으면 moved=false */
  gotoPage(page: number): Promise<{ moved: boolean }>;
  /**
   * 보이는 쪽 변경 구독(`page-nav-v1`). 스크롤·쪽 이동으로 현재 쪽이나 쪽 수가 바뀔 때 온다.
   * 생산자는 embed 프로파일에서만 심긴다
   */
  onPageChanged(listener: (event: RhwpPageChangedEventV1) => void): () => void;
  /** iframe 엘리먼트를 반환합니다 */
  readonly element: HTMLIFrameElement;
  // ── 브리지 표면 ────────────────────────────────────────────────

  /** studio 커맨드·메뉴. `list()` 는 레지스트리 전체, `menuModel()` 은 실제 메뉴 구조 */
  /** studio 의 AI 도구 (`agent-tools-v1`) */
  readonly agentTools: {
    list(): Promise<RhwpAgentToolDefV1[]>;
    call(name: string, input: unknown, options?: RhwpAgentToolCallOptionsV1): Promise<RhwpAgentToolResultV1>;
  };
  readonly commands: {
    list(): Promise<CommandInfo[]>;
    menuModel(): Promise<MenuNode[]>;
    isEnabled(id: string): Promise<boolean>;
    execute(
      id: string,
      params?: Record<string, unknown>,
      options?: { allowDialog?: boolean },
    ): Promise<CommandResult>;
    context(): Promise<Record<string, unknown>>;
  };

  /** 플러그인 수명. 올릴 수 있는 이름은 studio 의 allowlist 가 정한다 */
  readonly plugins: {
    list(): Promise<Array<{ id: string; apiVersion: number; active: boolean }>>;
    load(id: string): Promise<{ id: string; methods: string[] }>;
    unload(id: string): Promise<{ ok: true }>;
    invoke(id: string, method: string, args?: unknown[]): Promise<unknown>;
  };

  /** HwpCtrl API — `plugins.load('hwpctrl')` 이후 사용 */
  readonly hwpctrl: {
    call(method: string, args?: unknown[]): Promise<unknown>;
    /** 여러 호출을 한 메시지·한 트랜잭션으로. undo 도 1스텝 */
    batch(build: ((h: Record<string, (...args: unknown[]) => unknown>) => void)
      | Array<{ m: string; a?: unknown[] }>): Promise<unknown[]>;
    exportBytes(format?: 'hwp' | 'hwpx' | 'hml'): Promise<Uint8Array>;
    undo(): Promise<CommandResult>;
    redo(): Promise<CommandResult>;
    /**
     * HwpCtrl 커서를 사용자 캐럿 자리로 옮기고 새 `GetPos` 값을 준다. 캐럿이 머리말·꼬리말·각주·
     * 글상자 안이면 커서를 두고 `null`. 문서는 바꾸지 않으며 undo 항목도 만들지 않는다.
     */
    syncCursorFromCaret(): Promise<{ list: number; para: number; pos: number } | null>;
  };

  /** 메뉴·툴바·상태표시줄 표시. 숨겨도 커맨드는 실행된다 */
  readonly chrome: {
    get(): Promise<ChromeVisibility>;
    set(visibility: Partial<ChromeVisibility>): Promise<ChromeVisibility>;
  };

  /** 에디터를 제거합니다 */
  destroy(): void;
}

export interface CommandInfo {
  id: string;
  label: string;
  shortcutLabel?: string;
  icon?: string;
  enabled: boolean;
  opensDialog?: boolean;
}

export interface MenuItemNode {
  commandId?: string;
  label: string;
  enabled: boolean;
  submenu?: MenuItemNode[];
  /** 켜짐 상태인 토글 항목(조판 부호·격자 보기 등). 켜졌을 때만 true로 온다 */
  checked?: boolean;
  /** 항목의 `data-*` 값(`data-cmd` 제외). `commands.execute(commandId, params)` 에 그대로 넘긴다 */
  params?: Record<string, string>;
  /** 이름이 같은 항목과 구별되도록 메뉴에서 굵게 그린 항목. 그럴 때만 true로 온다 */
  bold?: boolean;
  /** 구분선. 이때 label은 빈 문자열, enabled는 false다 */
  separator?: boolean;
}

export interface MenuNode {
  menuId: string;
  label: string;
  items: MenuItemNode[];
}

export type CommandResult =
  | { ok: true }
  | { ok: false; reason: string; message?: string };

export interface ChromeVisibility {
  menu: boolean;
  toolbar: boolean;
  statusbar: boolean;
}

export interface StudioOptions extends EditorOptions {
  /** 부팅 직후 올릴 플러그인 id 목록 (예: `['hwpctrl']`) */
  plugins?: string[];
  /** 초기 chrome 표시 상태 */
  chrome?: Partial<ChromeVisibility>;
}

/**
 * HWP 에디터를 생성하여 지정된 컨테이너에 마운트합니다.
 *
 * @example
 * ```javascript
 * import { createEditor } from '@rhwp/editor';
 *
 * const editor = await createEditor('#container');
 * const resp = await fetch('document.hwp');
 * await editor.loadFile(await resp.arrayBuffer());
 * ```
 */
export declare function createEditor(
  container: string | HTMLElement,
  options?: EditorOptions,
): Promise<RhwpEditor>;

/**
 * studio 인스턴스를 만들어 컨테이너에 심습니다.
 *
 * `createEditor` 의 상위 집합입니다. 컨테이너 이동은 지원하지 않습니다 — iframe 을 DOM
 * 이동시키면 브라우저가 문서를 재로드하므로, 옮기려면 `destroy()` 후 다시 만듭니다.
 *
 * studio가 초기화(wasm 등)에 실패하면 `code: 'STUDIO_INIT_FAILED'`와 원인을 담은 오류로 거절합니다.
 */
export declare function createStudio(
  container: string | HTMLElement,
  options?: StudioOptions,
): Promise<RhwpEditor>;
