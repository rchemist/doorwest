// rhwp 편집기 SDK(vendor/rhwp-editor, @rhwp/editor)와 앱 사이의 유일한 경로.
// SDK 표면(타입·로딩 방식·호출 이름)은 이 파일 하나에만 적는다 — vendor가 바뀌면
// 여기만 고치고 hwp-editor.ts는 그대로 둔다.
//
// vendor가 아직 없으면 import가 실패해 null을 돌려준다(호출부가 화면에 알린다) —
// TypeScript는 vendor 없이도 컴파일된다. 타입은 vendor/rhwp-editor/index.d.ts의
// 표면을 지역 선언으로 똑같이 옮겨 둔 것이라, vendor가 갈아엎어져도 앱 쪽은 여기만 본다.

import { invoke } from '@tauri-apps/api/core';

/** ChromeVisibility(메뉴·툴바·상태표시줄 표시). */
export interface StudioChrome {
  menu: boolean;
  toolbar: boolean;
  statusbar: boolean;
}

/** createStudio 옵션 중 앱이 쓰는 자리. */
export interface StudioOptions {
  /** rhwp-studio URL. 앱 번들 안에서 서브하는 상대 경로(dist/studio/, vite 개발 서버). */
  studioUrl?: string;
  /** 같은 앱 번들의 studio를 커스텀 스킴 origin(tauri://localhost)에 심을 때 true(W0-A 패치). */
  trustedAppOrigin?: boolean;
  /** 부팅 직후 올릴 플러그인 id 목록. */
  plugins?: string[];
  /** 초기 chrome 표시 상태. */
  chrome?: Partial<StudioChrome>;
  /**
   * 호스트가 대신 받을 수명주기 단축키(host-shortcut-v1). 선언한 단축키는 studio 안의
   * 모든 키보드 경로에서 preventDefault되고 studio 자체 커맨드 대신 onHostShortcut 이벤트로 온다.
   */
  hostShortcuts?: string[];
  /** iframe load 뒤 연결 응답을 기다리는 시간(ms). trusted 모드는 넘기면 폴백 없이 실패한다. */
  handshakeTimeoutMs?: number;
}

/** getDocumentState()의 결과(앱이 쓰는 필드만). */
export interface StudioDocState {
  dirty: boolean;
  changeSeq: number;
  pageCount: number;
}

/** onDocumentChanged 이벤트(앱이 쓰는 필드만). */
export interface StudioChangedEvent {
  reason: string;
  changeSeq: number;
}

/**
 * onContentChanged 이벤트(content-change-events-v1). 사람 편집을 포함한 변경과 저장 상태
 * 초기화가 250ms 스로틀로 온다. 네이티브 메뉴와 같은 흐름은 onHostShortcut으로 오고,
 * 더티 표시는 이 이벤트의 dirty로 따라 간다(폴링 없음).
 */
export interface StudioContentChangedEvent {
  schemaVersion: number;
  reason: 'user-edit' | 'agent-edit' | 'host-save' | 'document-load';
  documentEpoch: number;
  changeSeq: number;
  dirty: boolean;
}

/** onHostShortcut 이벤트(host-shortcut-v1). 호스트가 선언한 단축키가 studio 안에서 눌렸다. */
export interface StudioHostShortcutEvent {
  schemaVersion: number;
  commandId: string;
}

/** 캐럿 자리 서식 상태(format-state-v1). 서식 막대가 그대로 보여준다. */
export interface StudioFormatState {
  schemaVersion: 1;
  hasDocument: boolean;
  bold: boolean;
  italic: boolean;
  underline: boolean;
  strikethrough: boolean;
  /** 캐럿 문단 스타일 이름(바탕글 등). */
  styleName: string | null;
  fontFamily: string | null;
  fontSizePt: number | null;
  textColor: string | null;
  highlightColor: string | null;
  align: string | null;
  lineSpacing: number | null;
  bullet: boolean;
  numbering: boolean;
}

/** 빈 문서(없음) 상태. studio가 닿지 않을 때 막대를 비운다. */
export const EMPTY_FORMAT_STATE: StudioFormatState = {
  schemaVersion: 1,
  hasDocument: false,
  bold: false,
  italic: false,
  underline: false,
  strikethrough: false,
  styleName: null,
  fontFamily: null,
  fontSizePt: null,
  textColor: null,
  highlightColor: null,
  align: null,
  lineSpacing: null,
  bullet: false,
  numbering: false,
};

/** hwpctrl 플러그인 API(앱이 쓰는 자리만). */
export interface StudioHwpctrl {
  exportBytes(format?: 'hwp' | 'hwpx' | 'hml'): Promise<Uint8Array>;
  undo(): Promise<unknown>;
  redo(): Promise<unknown>;
}

/** agent-tools-v1: studio의 AI 도구 정의. inputSchema는 JSON Schema. */
export interface AgentToolDefV1 {
  name: string;
  description: string;
  inputSchema: object;
  kind: 'read' | 'write' | 'command';
}

export interface AgentToolCallOptionsV1 {
  /** 기본 apply. propose는 제안만 만들고 문서를 바꾸지 않는다. */
  mode?: 'apply' | 'propose';
  /** 쓰기·명령 도구: 문서의 changeSeq가 다르면 STALE로 거절한다. */
  expectedChangeSeq?: number;
  expectedDocumentEpoch?: number;
  boundaryId?: string;
}

export interface AgentToolResultV1 {
  schemaVersion: 1;
  ok: boolean;
  /** 모델에 그대로 줄 글(문서 글은 <document_content> 경계로 감싸여 온다). */
  content: string;
  isError: boolean;
  code?: 'REFUSED' | 'STALE' | 'NO_DOCUMENT' | 'UNKNOWN_TOOL' | 'INVALID_INPUT' | 'FAILED';
  proposal?: {
    tool: string;
    location: object;
    prefix: string;
    removed: string;
    inserted: string;
    suffix: string;
    format?: object;
    note?: string;
  };
  applied: boolean;
  changeSeqBefore: number;
  changeSeqAfter: number;
  documentEpoch?: number;
}

export interface StudioSealedExport extends StudioSaveReceipt {
  bytes: Uint8Array;
}

export interface StudioSaveReceipt {
  exportId: string;
  documentEpoch: number;
  changeSeq: number;
  format: 'hwp' | 'hwpx';
  protection: 'password-protected';
}

/** createStudio가 돌려주는 studio 창의 표면(앱이 쓰는 자리만). */
export interface StudioInstance {
  loadFile(
    data: ArrayBuffer | Uint8Array,
    fileName?: string,
    options?: { skipUnsavedGuard?: boolean; suppressDialogs?: boolean },
  ): Promise<{ pageCount: number }>;
  /** 저장 형식 통지: dirty 해제 + 자동복구 draft 정리까지 끝난 뒤 resolve(저장 성공 뒤에만). */
  notifySaved(fileName?: string): Promise<{ ok: true; wasDirty: boolean }>;
  /** 저장에 암호가 필요한 문서인지(password-save-v1). */
  getSaveProtectionState(): Promise<{ requiresPasswordForSave: boolean; documentEpoch: number; changeSeq: number }>;
  /** 지금 리비전의 암호본(password-save-v1). 평문은 어디에도 남기지 않는다. */
  exportPasswordProtectedDocument(request: {
    schemaVersion: 1;
    format: 'hwp' | 'hwpx';
    password: string;
    expectedDocumentEpoch: number;
    expectedChangeSeq: number;
  }): Promise<StudioSealedExport>;
  /** 위 내보내기를 파일에 다 쓴 뒤에만 부른다. */
  acknowledgeHostSave(request: StudioSaveReceipt & { schemaVersion: 1 }): Promise<{ ok: true }>;
  /** 문서 상태(dirty·changeSeq). 사람 편집 dirty 판정은 이걸 주기적으로 읽는다. */
  getDocumentState(): Promise<StudioDocState>;
  /** 에이전트 apply/revert가 commit된 뒤 부르는 리스너 등록. 끊는 함수를 돌려준다. */
  onDocumentChanged(listener: (event: StudioChangedEvent) => void): () => void;
  /** 사람 편집 포함 변경 알림(content-change-events-v1). 더티 표시는 여기로 따라 간다. */
  onContentChanged(listener: (event: StudioContentChangedEvent) => void): () => void;
  /** 호스트 선언 단축키가 눌렸을 때(host-shortcut-v1, hostShortcuts 옵션으로 선언). */
  onHostShortcut(listener: (event: StudioHostShortcutEvent) => void): () => void;
  /** studio 커맨드 실행(도구 막대·찾기·확대). */
  readonly commands: {
    execute(
      id: string,
      params?: Record<string, unknown>,
      options?: { allowDialog?: boolean },
    ): Promise<{ ok: boolean; reason?: string; message?: string }>;
    isEnabled(id: string): Promise<boolean>;
    list(): Promise<Array<{ id: string; enabled?: boolean }>>;
    menuModel(): Promise<StudioMenuNode[]>;
    context(): Promise<{
      hasDocument: boolean;
      canUndo: boolean;
      canRedo: boolean;
      zoom: number;
      editMode: string;
      isFormMode: boolean;
    }>;
  };
  /** 캐럿 자리 서식 상태(format-state-v1, 서식 막대 표시용). */
  getFormatState(): Promise<StudioFormatState>;
  /** 캐럿 자리 서식 변경 구독(format-state-v1). */
  onFormatChanged(listener: (event: { schemaVersion: 1; state: unknown }) => void): () => void;
  /** 쪽 이동(page-nav-v1, page는 0부터). */
  gotoPage(page: number): Promise<{ moved: boolean }>;
  /** 보이는 쪽 변경 구독(page-nav-v1, page는 0부터). */
  onPageChanged(listener: (event: { schemaVersion: 1; page: number; pageCount: number }) => void): () => void;
  /** 쪽 미리보기 SVG. */
  getPageSvg(page?: number, options?: { profile?: string }): Promise<string>;
  /** 현재 캐럿/선택(쪽·구역·문단). selection-context-v1의 부분 모양이다. */
  getSelectionContext(): Promise<{
    /** 편집마다 늘어나는 번호(문서를 내보내지 않고 읽는다). */
    changeSeq: number;
    page: number;
    target: { section: number; paragraph: number } | null;
  }>;
  /** AI 도구(agent-tools-v1). 옛 vendor에는 없고, 옛 studio면 호출이 거절된다. */
  readonly agentTools?: {
    list(): Promise<AgentToolDefV1[]>;
    call(name: string, input: unknown, options?: AgentToolCallOptionsV1): Promise<AgentToolResultV1>;
  };
  /** 플러그인 수명. 부팅 옵션 plugins로 이미 올라 있지만 다시 보장할 때 쓴다. */
  readonly plugins: {
    load(id: string): Promise<{ id: string; methods: string[] }>;
  };
  /** HwpCtrl API — plugins.load('hwpctrl') 이후 사용 가능. */
  readonly hwpctrl: StudioHwpctrl;
  /** 편집기 iframe(포커스·살펴보기용). */
  readonly element: HTMLIFrameElement;
  /** 에디터를 제거한다. */
  destroy(): void;
}

type CreateStudio = (
  container: HTMLElement,
  options?: StudioOptions,
) => Promise<StudioInstance>;

const SDK_URL = '/rhwp-editor/index.js';
const STUDIO_URL = 'studio/index.html';
const TRUSTED_APP_ORIGIN = true;
/** 네이티브 메뉴 가속기와 같은 수명주기 단축키를 studio 대신 앱이 받는다.
 * print는 네이티브 메뉴에 인쇄 항목이 없어 아직 클레임하지 않는다. */
const HOST_SHORTCUTS = ['file:save', 'file:save-as', 'file:open', 'file:close'];
/** SDK 기본 1초는 CPU가 바쁠 때 studio 응답보다 짧다 — trusted 모드는 넘기면 곧장 실패한다. */
const HANDSHAKE_TIMEOUT_MS = 10_000;

/** 부팅 실패 사유를 터미널 로그(DW)로 남긴다 — 화면 문구는 사유를 가린다. */
function logBootFailure(stage: string, error: unknown): void {
  const text = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
  void invoke('dw_log', { msg: `hwp_boot_failed stage=${stage} ${text}` }).catch(() => {});
}

/** vendor SDK가 없거나 읽지 못하면 null — 호출부(HwpEditor)가 화면에 알린다. */
export async function createHwpStudio(container: HTMLElement): Promise<StudioInstance | null> {
  try {
    const mod = (await import(/* @vite-ignore */ SDK_URL)) as { createStudio?: CreateStudio };
    const createStudio = mod.createStudio;
    if (typeof createStudio !== 'function') {
      logBootFailure('sdk', 'createStudio missing');
      return null;
    }
    const studio = await createStudio(container, {
      studioUrl: STUDIO_URL,
      plugins: ['hwpctrl'],
      chrome: { menu: false, toolbar: false, statusbar: false },
      trustedAppOrigin: TRUSTED_APP_ORIGIN,
      hostShortcuts: HOST_SHORTCUTS,
      handshakeTimeoutMs: HANDSHAKE_TIMEOUT_MS,
    });
    // hwpctrl이 아직 안 올라 있으면 여기서 보장한다(부팅 옵션과 겹쳐도 무해하다고 본다).
    if (!studio.hwpctrl) {
      try {
        await studio.plugins.load('hwpctrl');
      } catch (error) {
        logBootFailure('hwpctrl', error);
        studio.destroy();
        return null;
      }
      if (!studio.hwpctrl) {
        logBootFailure('hwpctrl', 'plugin missing after load');
        studio.destroy();
        return null;
      }
    }
    return studio;
  } catch (error) {
    logBootFailure('create', error);
    return null;
  }
}

/** studio의 여는 암호 창에 있는 입력 칸. */
export const PASSWORD_INPUT_ID = 'hwp-password-input';
/** 문서 싣기가 멈췄다고 보는 시간(SDK의 긴 요청 한도와 같다). 암호 창이 떠 있는 동안은 세지 않는다. */
export const LOAD_LIMIT_MS = 60_000;
/** 타이머가 받는 가장 긴 시간. */
const NO_SDK_LIMIT = 2_147_483_647;
const TICK_MS = 1_000;

/**
 * 문서를 싣는다. SDK의 시간 제한은 사람이 암호를 치는 동안에도 흘러서, 이 요청에서만 늘리고
 * 여기서 잰다. SDK에 요청별 제한이 없어 transport의 값을 요청을 보내는 동안만 바꾼다. 그 자리가
 * 없어지면 SDK의 제한이 그대로 적용된다(fixtures/load-limit.test.mjs가 vendor SDK로 확인한다).
 */
export function loadStudioFile(
  studio: StudioInstance,
  data: Uint8Array,
  fileName: string,
): Promise<{ pageCount: number }> {
  const load = (): Promise<{ pageCount: number }> =>
    // 임베드에서는 안내창(검증·글꼴 감지)이 loadFile 응답을 잠그지 않게 억제한다(SDK 기본값).
    studio.loadFile(data, fileName, { skipUnsavedGuard: true, suppressDialogs: true });
  const transport = (studio as { _transport?: { _requestTimeoutMs?: number } })._transport;
  if (!transport) return load();
  const kept = transport._requestTimeoutMs;
  transport._requestTimeoutMs = NO_SDK_LIMIT;
  let loading: Promise<{ pageCount: number }>;
  try {
    loading = load();
  } finally {
    transport._requestTimeoutMs = kept;
  }
  return new Promise((resolve, reject) => {
    let spent = 0;
    const timer = setInterval(() => {
      const asking = studio.element?.contentDocument?.getElementById(PASSWORD_INPUT_ID);
      spent = asking ? 0 : spent + TICK_MS;
      if (spent < LOAD_LIMIT_MS) return;
      clearInterval(timer);
      reject(new Error('Request timeout: loadFile'));
    }, TICK_MS);
    loading.then(resolve, reject).finally(() => clearInterval(timer));
  });
}

/** hwpctrl 플러그인 접근(저장·되돌리기). */
export function resolveHwpctrl(studio: StudioInstance): StudioHwpctrl | null {
  return studio.hwpctrl ?? null;
}

/** studio 메뉴 구조(commands.menuModel). */
export interface StudioMenuItem {
  commandId?: string;
  label: string;
  enabled: boolean;
  submenu?: StudioMenuItem[];
  /** 켜진 토글(조판 부호 등). 켜졌을 때만 true. */
  checked?: boolean;
  /** 구분선. */
  separator?: boolean;
  /** 항목의 실행 값(data-*). 명령을 실행할 때 그대로 넘긴다. */
  params?: Record<string, string>;
  /** 이름이 같은 항목과 구별하려고 studio가 굵게 그린 항목. */
  bold?: boolean;
}
export interface StudioMenuNode {
  menuId: string;
  label: string;
  items: StudioMenuItem[];
}

/** studio 명령 실행. allowDialog는 찾기처럼 대화상자를 여는 명령에만 true. */
export async function execStudio(
  studio: StudioInstance,
  commandId: string,
  params?: Record<string, unknown>,
  allowDialog = false,
): Promise<boolean> {
  try {
    const result = await studio.commands.execute(commandId, params, { allowDialog });
    return Boolean(result?.ok);
  } catch {
    return false;
  }
}

/**
 * studio 명령 목록(id → 가능 여부). 실패하면 빈 목록(호출부는 단추를 숨긴다).
 * 목록 응답의 enabled는 그 순간의 canExecute다.
 */
export async function listStudio(studio: StudioInstance): Promise<Map<string, boolean>> {
  try {
    const list = await studio.commands.list();
    return new Map((list ?? []).map((c) => [c.id, c.enabled !== false]));
  } catch {
    return new Map();
  }
}

/** studio 명령 가능 여부. 실패하면 false(호출부는 단추를 끈다). */
export async function isStudioEnabled(studio: StudioInstance, id: string): Promise<boolean> {
  try {
    return await studio.commands.isEnabled(id);
  } catch {
    return false;
  }
}

/** studio 편집 맥락(zoom·되돌리기 가능 여부). 실패하면 null. */
export async function contextStudio(
  studio: StudioInstance,
): Promise<{ canUndo: boolean; canRedo: boolean; zoom: number } | null> {
  try {
    const c = await studio.commands.context();
    return { canUndo: c.canUndo, canRedo: c.canRedo, zoom: c.zoom };
  } catch {
    return null;
  }
}

/** 캐럿 자리 서식 상태. 실패하면 빈 상태(막대를 비운다). */
export async function formatStateStudio(studio: StudioInstance): Promise<StudioFormatState> {
  try {
    return await studio.getFormatState();
  } catch {
    return EMPTY_FORMAT_STATE;
  }
}

/** AI 도구 통로. 지원하지 않는 편집기면 던진다(문구는 모델이 읽는다). */
export function agentToolsOf(studio: StudioInstance): NonNullable<StudioInstance['agentTools']> {
  const tools = studio.agentTools;
  if (!tools) throw new Error('This build of the editor does not support AI tools (agent-tools-v1).');
  return tools;
}

/** 쪽 미리보기 SVG. 실패하면 null(번호 상자로 대신 그린다). */
export async function pageSvgStudio(studio: StudioInstance, page: number): Promise<string | null> {
  try {
    const svg = await studio.getPageSvg(page, { profile: 'fastPreview' });
    return typeof svg === 'string' && svg.length > 0 ? svg : null;
  } catch {
    return null;
  }
}
