// Office 문서 탭: LibreOfficeKit이 그린 256px 타일 가운데 화면에 보이는 것만 캔버스에 놓는다.
// 무효가 온 타일만 다시 그리고(옛 그림은 새 그림이 올 때까지 둔다), 시트·슬라이드는 아래 막대로 바꾼다.
//
// 입력: 마우스는 타일 위의 자리를 twip으로, 키와 IME는 커서 자리에 둔 숨은 입력 칸(imeEl)으로 받아
// 엔진에 보낸다(규칙은 office-input.ts). 커서·선택·칸 테두리는 타일 위에 덧그린다.
// W3c의 MCP 도구는 `docKey`로 같은 문서를 가리킨다.
import { invoke } from '@tauri-apps/api/core';

import { onAway } from './away';
import type { DocEditor, EditorCommand } from './editors';
import { extensionOf, familyOf, saveAsFormats } from './export-formats';
import { t, tx } from './i18n';
import { svg } from './icons';
import {
  composedInputs,
  composingInputs,
  DirtyState,
  inputEventInputs,
  keyInput,
  mayEdit,
  modifierBits,
  parseHeaders,
  parseState,
  type Header,
  type OfficeInput,
} from './office-input';
import {
  listenOffice,
  officeAgent,
  officeClose,
  officeCopy,
  officeExport,
  type OfficeExportFormat,
  officeExportPdf,
  officePrint,
  officeGone,
  officeInfo,
  officeInput,
  officeOpen,
  officePaste,
  officePagePng,
  officeSetPart,
  officeSetView,
  officeTile,
  officeValues,
  onOfficeStopped,
  onOfficeEvent,
  TILE_PX,
  TWIPS_PER_PX,
  type OfficeAgentReply,
  type OfficeEvent,
  type OfficeInfo,
  type OfficeKind,
  type Rect,
} from './office';
import { nativePaste } from './native-paste';
import { dropInvisibleColors } from './paste-colors';
import { notice } from './dialog';
import { clockTime } from './time-text';
import { hasDiagram, isOdp, loadName } from './slide-draft';

function openErrorText(code: string): string {
  switch (code) {
    case 'engine_missing':
    case 'engine_load':
      return t('문서 엔진을 불러오지 못했습니다');
    case 'sheets_unsupported':
      return t('Windows에서는 아직 스프레드시트를 볼 수 없습니다. 파일은 바뀌지 않았습니다.');
    case 'write_denied':
      return t('작업용 사본을 쓰지 못하게 막혀 있어 문서를 열지 못했습니다. 보안 프로그램 때문일 수 있습니다.');
    default:
      return t('파일을 읽지 못했습니다');
  }
}

/** 열지 못한 문서에 도구를 부른 에이전트에게 주는 글. */
function openErrorForAgent(code: string): string {
  switch (code) {
    case 'sheets_unsupported':
      return 'Viewing spreadsheets is not supported on Windows yet. The file was not changed.';
    case 'write_denied':
      return 'Writing the working copy was blocked, so the document could not be opened. Security software may be the cause.';
    default:
      return 'The document engine could not open this document.';
  }
}

const MIN_ZOOM = 0.25;
const MAX_ZOOM = 4;
const ZOOM_STEP = 1.2;
/** 화면 밖으로 이만큼(타일 수) 더 그려 둔다. */
const MARGIN_TILES = 1;
/** 한꺼번에 보내는 타일 요청. 엔진은 하나씩 그리므로 쌓아 두면 지난 자리를 그리게 된다. */
const MAX_INFLIGHT = 3;

/** 앱 명령 id(메뉴·도구 막대) → `.uno:` 명령. 시트의 맞춤은 이름이 다르다. */
const UNO: Record<string, string> = {
  bold: '.uno:Bold',
  italic: '.uno:Italic',
  underline: '.uno:Underline',
  strike: '.uno:Strikeout',
  'align-left': '.uno:LeftPara',
  'align-center': '.uno:CenterPara',
  'align-right': '.uno:RightPara',
  'align-justify': '.uno:JustifyPara',
  bullet: '.uno:DefaultBullet',
  numbering: '.uno:DefaultNumbering',
  'indent-in': '.uno:IncrementIndent',
  'indent-out': '.uno:DecrementIndent',
  'size-up': '.uno:Grow',
  'size-down': '.uno:Shrink',
};
const SHEET_UNO: Record<string, string> = {
  'align-left': '.uno:AlignLeft',
  'align-center': '.uno:AlignHorizontalCenter',
  'align-right': '.uno:AlignRight',
  'align-justify': '.uno:AlignBlock',
};

interface Tile {
  i: number;
  j: number;
  canvas: HTMLCanvasElement;
  painted: boolean;
  /** 다시 그려야 한다. */
  stale: boolean;
  inflight: boolean;
  failed: boolean;
}

/** LOK의 명령 인자 JSON. */
function unoArgs(values: Record<string, [type: string, value: string | number | boolean]>): string {
  return JSON.stringify(
    Object.fromEntries(Object.entries(values).map(([name, [type, value]]) => [name, { type, value }])),
  );
}

const DRAFT_LEFT = '보관한 내용을 다시 싣지 못했습니다. 남겨 두었으니 홈의 저장하지 못한 문서에서 되살릴 수 있습니다';

/** 엔진이 멈춘 탭에 온 에이전트 호출의 답. */
export const STOPPED_FOR_AGENT =
  'The document engine stopped. Edits since the last save of this document may be lost. '
  + 'Ask the user to press the reopen button on its tab, or close the document and open it again.';

function forAgent(error: unknown): never {
  throw String(error) === 'engine_crashed' ? new Error(STOPPED_FOR_AGENT) : error;
}

const searchInput = (text: string, backward: boolean): OfficeInput => ({
  type: 'uno',
  command: '.uno:ExecuteSearch',
  args: unoArgs({
    'SearchItem.SearchString': ['string', text],
    'SearchItem.Backward': ['boolean', backward],
    'SearchItem.Command': ['long', 0],
  }),
});

/** 되살린 PPTX를 알리는 말(t()로 감싸 쓴다). */
export const DETOUR_NOTE = '되살린 슬라이드는 테마 글꼴·색, 쓰지 않는 레이아웃, 다이어그램이 원본과 다를 수 있습니다';

export class OfficeEditor implements DocEditor {
  readonly container: HTMLElement;
  private scrollEl: HTMLElement;
  private sheetEl: HTMLElement;
  private barEl: HTMLElement;
  private busyEl: HTMLElement;
  private busyText: HTMLElement;
  private info: OfficeInfo | null = null;
  private key: number | null = null;
  private zoom = 1;
  private tiles = new Map<string, Tile>();
  /** 배율·시트가 바뀌면 올린다. 지난 세대의 타일 응답은 버린다. */
  private generation = 0;
  private inflight = 0;
  private frame = 0;
  private viewTimer: ReturnType<typeof setTimeout> | null = null;
  private infoTimer: ReturnType<typeof setTimeout> | null = null;
  private offEvents: (() => void) | null = null;
  private observer: ResizeObserver;
  private dirty = new DirtyState();
  private shownDirty = false;
  private saveMark = 0;
  /** 되돌리기·다시 하기 횟수 — 바뀜 표시와 따로 세어 `changeSeq`에만 더한다. */
  private historyMoves = 0;
  private contentCbs: Array<() => void> = [];
  /** 에이전트 쓰기 뒤의 `changeSeq` → 그 쓰기의 undo 단계 수. */
  private writes = new Map<number, number>();
  /** 프레젠테이션을 파일로 내보낸 횟수. 그보다 앞선 쓰기는 단계 수로 되돌릴 수 없다. */
  private exportEpoch = 0;
  /** 되살린 내용을 원본에 쓰면 원본의 다이어그램이 도형으로 바뀐다. */
  private diagramRisk = false;
  private frameEl: HTMLElement;
  private cornerEl: HTMLElement;
  private columnsEl: HTMLElement;
  private rowsEl: HTMLElement;
  private overlayEl: HTMLElement;
  private imeEl: HTMLTextAreaElement;
  private findEl: HTMLElement;
  private findInput: HTMLInputElement;
  private findNote: HTMLElement;
  private composing = false;
  private cursor: Rect | null = null;
  private cursorVisible: boolean;
  private selection: Rect[] = [];
  private cell: Rect | null = null;
  private graphic: Rect | null = null;
  /** 키로 옮긴 뒤에는 커서·칸이 보이게 따라간다. */
  private follow = false;
  private dragging = false;
  private dragFrame = 0;
  /** 끌어 옮긴 횟수. 그림·표 크기 바꾸기는 편집 번호에 잡히지 않는다. */
  private drags = 0;
  /** 마지막으로 엔진에 입력을 보낸 때. */
  private sentAt = 0;
  private dragged = false;
  private headers: { columns: Header[]; rows: Header[] } = { columns: [], rows: [] };
  private headerTimer: ReturnType<typeof setTimeout> | null = null;
  /** 이 문서에서 마지막으로 복사한 글 — 같으면 서식까지 담긴 엔진 클립보드를 붙인다. */
  private copied = '';
  /** 엔진이 알려 준 명령 상태(".uno:Bold" → "true"). */
  readonly states = new Map<string, string>();
  private stateCb: (() => void) | null = null;
  private offWindow: (() => void) | null = null;
  private dirtyCb: (() => void) | null = null;
  private statusCb: (() => void) | null = null;
  private tornDown = false;
  private fitPending = false;
  private openedAt = 0;
  private firstPaintLogged = false;
  private lastStatus = '';
  /** 열 때 받았거나 마지막으로 저장한 바이트 — 엔진이 죽으면 여기서 다시 연다. */
  private saved: Uint8Array | null = null;
  private exported: Uint8Array | null = null;
  private name = '';
  /** 다른 형식으로 저장하려고 뜬 바이트의 형식·이름. 파일에 쓴 뒤(markSaved) 이 문서의 것이 된다. */
  private pending: { kind: OfficeKind; name: string } | null = null;
  /** 엔진이 멈췄다는 안내. 있으면 다시 열기 전까지 문서가 없다. */
  private stoppedEl: HTMLElement | null = null;
  /** 엔진이 멈춘 뒤 다시 싣기 전. 바뀜 표시를 내리기 전에 세운다. */
  private lost = false;
  /** 마지막으로 보관한 임시 내용. 앱이 준다. */
  recover: (() => Promise<{ bytes: Uint8Array; takenAt: number } | null>) | null = null;
  private recovery: Promise<{ bytes: Uint8Array; takenAt: number } | null> = Promise.resolve(null);
  /** 그 보관본을 지우지 않고 목록에 남긴다. 앱이 준다. */
  keepDraft: (() => Promise<void>) | null = null;
  /** 문서를 열지 못했으면 그 오류 코드. */
  private openError = '';
  private offStopped: () => void;
  private pager: { prev: HTMLButtonElement; count: HTMLElement; next: HTMLButtonElement } | null = null;

  constructor(private kind: OfficeKind) {
    this.container = document.createElement('div');
    this.container.className = 'office-host';
    this.cursorVisible = kind !== 'xlsx' && kind !== 'ods';
    this.scrollEl = document.createElement('div');
    this.scrollEl.className = 'office-scroll';
    this.sheetEl = document.createElement('div');
    this.sheetEl.className = 'office-sheet';
    this.overlayEl = document.createElement('div');
    this.overlayEl.className = 'office-overlay';
    this.imeEl = document.createElement('textarea');
    this.imeEl.className = 'office-ime';
    this.imeEl.setAttribute('aria-label', t('문서 입력'));
    this.imeEl.autocapitalize = 'off';
    this.imeEl.autocomplete = 'off';
    this.imeEl.spellcheck = false;
    this.imeEl.setAttribute('autocorrect', 'off');
    this.sheetEl.append(this.overlayEl, this.imeEl);
    this.scrollEl.append(this.sheetEl);
    this.frameEl = document.createElement('div');
    this.frameEl.className = 'office-frame';
    this.cornerEl = document.createElement('div');
    this.cornerEl.className = 'office-corner';
    this.columnsEl = document.createElement('div');
    this.columnsEl.className = 'office-columns';
    this.rowsEl = document.createElement('div');
    this.rowsEl.className = 'office-rows';
    for (const el of [this.cornerEl, this.columnsEl, this.rowsEl]) el.hidden = true;
    this.frameEl.append(this.cornerEl, this.columnsEl, this.rowsEl, this.scrollEl);
    this.findEl = document.createElement('div');
    this.findEl.className = 'office-find';
    this.findEl.hidden = true;
    this.findInput = document.createElement('input');
    this.findInput.type = 'search';
    this.findNote = document.createElement('span');
    this.barEl = document.createElement('div');
    this.barEl.className = 'office-bar';
    this.barEl.hidden = true;
    this.busyEl = document.createElement('div');
    this.busyEl.className = 'office-busy';
    this.busyEl.setAttribute('role', 'status');
    this.busyEl.hidden = true;
    const spinner = document.createElement('span');
    spinner.className = 'office-spinner';
    this.busyText = document.createElement('span');
    this.busyEl.append(spinner, this.busyText);
    this.container.append(this.findEl, this.frameEl, this.barEl, this.busyEl);
    this.buildFind();
    this.bindInput();

    this.scrollEl.addEventListener(
      'scroll',
      () => {
        this.schedule();
        this.drawHeaders();
      },
      { passive: true },
    );
    // 트랙패드 벌리기는 ctrlKey가 붙은 wheel로 온다.
    this.scrollEl.addEventListener(
      'wheel',
      (e) => {
        this.follow = false;
        if (!e.ctrlKey) return;
        e.preventDefault();
        this.setZoom(this.zoom * Math.exp(-e.deltaY / 100));
      },
      { passive: false },
    );
    // 탭이 가려졌다 다시 보일 때와 창 크기가 바뀔 때.
    this.observer = new ResizeObserver(() => this.layout());
    this.observer.observe(this.scrollEl);
    this.offStopped = onOfficeStopped(() => {
      if (this.key !== null && officeGone(this.key)) this.engineStopped();
    });
  }

  // ── 열기 ────────────────────────────────────────
  /** load가 끝날 때까지(성공·실패 모두) 기다린다. 실패면 docKey가 null이다. */
  whenLoaded(): Promise<void> {
    return this.loaded;
  }

  async load(bytes: Uint8Array, name: string): Promise<void> {
    try {
      await this.loadInto(bytes, name);
    } finally {
      this.settleLoad();
    }
  }

  private async loadInto(bytes: Uint8Array, name: string): Promise<void> {
    this.openedAt = performance.now();
    this.saved = bytes;
    this.name = name;
    this.showBusy(t('문서를 여는 중'));
    try {
      await listenOffice();
      const { key, info } = await officeOpen(bytes, loadName(bytes, name));
      if (this.tornDown) {
        void officeClose(key).catch(() => {});
        return;
      }
      this.attach(key, info);
      this.zoom = 1;
      this.fitPending = true;
      this.layout();
      this.renderBar();
      this.stateCb?.();
      // 여는 답보다 죽음 알림이 먼저 올 수 있다.
      if (officeGone(key)) this.engineStopped();
    } catch (error) {
      this.hideBusy();
      if (String(error) === 'engine_crashed') return this.engineStopped();
      void invoke('dw_log', { msg: `office_load_failed ${String(error)}` }).catch(() => {});
      this.openError = String(error);
      this.showError(openErrorText(this.openError));
    }
  }

  private attach(key: number, info: OfficeInfo): void {
    this.offEvents?.();
    this.key = key;
    this.info = info;
    this.offEvents = onOfficeEvent(key, (event) => this.onEvent(event));
  }

  // ── 엔진이 멈췄을 때 ────────────────────────────
  /** 엔진 도우미가 죽었다. 다시 열기를 기다리고, 임시 보관본이 있으면 그것으로 되살린다. */
  private engineStopped(): void {
    if (this.tornDown || this.stoppedEl) return;
    const unsaved = this.dirty.dirty;
    this.lost = true;
    this.offEvents?.();
    this.offEvents = null;
    this.key = null;
    this.composing = false;
    this.dragging = false;
    this.states.clear();
    this.clearOverlay();
    this.resetTiles();
    this.hideBusy();
    this.findEl.hidden = true;
    this.dirty.discard();
    this.reportDirty();

    const panel = document.createElement('div');
    panel.className = 'office-stopped';
    panel.setAttribute('role', 'alert');
    const title = document.createElement('div');
    title.className = 'viewer-name';
    title.textContent = t('문서 엔진이 멈췄습니다');
    const note = document.createElement('div');
    note.textContent = unsaved ? '' : t('저장하지 않은 변경은 없었습니다');
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'office-reopen';
    button.textContent = t('다시 열기');
    button.addEventListener('click', () => void this.reopen(button, note));
    panel.append(title, note, button);
    this.stoppedEl = panel;
    this.container.append(panel);
    this.recovery = Promise.resolve(null);
    if (unsaved) {
      button.disabled = true;
      let unreadable = false;
      // 읽지 못했으면 지우지 않고 남긴다. 저장한 내용으로 다시 연다.
      this.recovery = (this.recover?.() ?? Promise.resolve(null)).catch(async () => {
        unreadable = true;
        await this.keepDraft?.();
        return null;
      });
      void this.recovery.then((draft) => {
        button.disabled = false;
        if (draft) note.textContent = tx('{time}까지 고친 내용을 다시 열 때 되살립니다', { time: clockTime(draft.takenAt) });
        else note.textContent = unreadable ? t(DRAFT_LEFT) : t('마지막으로 저장한 뒤에 고친 내용은 사라졌습니다');
      });
    }
    this.contentChanged();
    this.stateCb?.();
  }

  /** 도우미를 다시 띄우고 임시 보관본이나 마지막으로 저장한 내용을 싣는다. */
  private async reopen(button: HTMLButtonElement, note: HTMLElement): Promise<void> {
    if (!this.saved) return;
    button.disabled = true;
    // 엔진을 새로 올리면 몇 초 걸린다.
    this.showBusy(t('문서를 여는 중'));
    try {
      await listenOffice();
      let draft = await this.recovery;
      let opened: Awaited<ReturnType<typeof officeOpen>> | null = null;
      let fellBack = false;
      if (draft) {
        opened = await officeOpen(draft.bytes, loadName(draft.bytes, this.name)).catch(() => null);
        // 보관본을 싣지 못하면 다시 열 길이 막히지 않게 저장한 내용으로 돌아간다.
        if (!opened || officeGone(opened.key)) {
          if (opened) void officeClose(opened.key).catch(() => {});
          await this.dropRecovery();
          opened = draft = null;
          fellBack = true;
        }
      }
      const { key, info } = opened ?? (await officeOpen(this.saved, loadName(this.saved, this.name)));
      if (this.tornDown || officeGone(key)) {
        void officeClose(key).catch(() => {});
        button.disabled = false;
        this.hideBusy();
        return;
      }
      if (!this.info) this.fitPending = true;
      this.openedAt = performance.now();
      this.firstPaintLogged = false;
      this.attach(key, info);
      this.clearStopped();
      this.hideBusy();
      // 다시 실은 것이 ODP면 원본과의 차이가 이어지고, 저장한 내용이면 없다.
      const source = draft ? draft.bytes : this.saved;
      this.diagramRisk =
        this.kind !== 'odp' && isOdp(source) && (this.diagramRisk || (!isOdp(this.saved) && hasDiagram(this.saved)));
      if (draft) {
        this.holdDirty();
        const back = tx('{time}까지 고친 내용을 되살렸습니다. 그 뒤에 고친 것은 사라졌습니다', { time: clockTime(draft.takenAt) });
        const differs = this.kind !== 'odp' && isOdp(source) ? `. ${t(DETOUR_NOTE)}` : '';
        notice(back + differs);
      }
      if (fellBack) notice(t(DRAFT_LEFT));
      this.lost = false;
      // 다시 실은 문서에는 undo 기록이 없다.
      this.exportEpoch += 1;
      this.contentChanged();
      this.layout();
      this.renderBar();
      this.stateCb?.();
      this.focus();
    } catch (error) {
      button.disabled = false;
      this.hideBusy();
      note.textContent = String(error) === 'write_denied' ? openErrorText('write_denied') : t('문서 엔진을 불러오지 못했습니다');
      void invoke('dw_log', { msg: `office_reopen_failed ${String(error)}` }).catch(() => {});
    }
  }

  /** 보관본을 남기고, 다음 다시 열기는 저장한 내용으로 한다. */
  private async dropRecovery(): Promise<void> {
    this.recovery = Promise.resolve(null);
    await this.keepDraft?.();
  }

  private clearStopped(): void {
    this.stoppedEl?.remove();
    this.stoppedEl = null;
  }

  private clearOverlay(): void {
    this.cursor = null;
    this.cell = null;
    this.graphic = null;
    this.selection = [];
    this.drawOverlay();
  }

  /** 엔진이 멈춰 다시 열기를 기다리는 탭인가. */
  get engineLost(): boolean {
    return this.stoppedEl !== null;
  }

  private showError(message: string): void {
    const el = document.createElement('div');
    el.className = 'viewer-empty';
    el.textContent = message;
    this.container.replaceChildren(el);
  }

  private showBusy(message: string): void {
    this.busyText.textContent = message;
    this.busyEl.hidden = false;
  }

  private hideBusy(): void {
    this.busyEl.hidden = true;
  }

  /** 0.5초를 넘기는 일에만 진행 표시를 띄운다. */
  private async withBusy<T>(message: string, work: Promise<T>): Promise<T> {
    const timer = setTimeout(() => this.showBusy(message), 500);
    try {
      return await work;
    } finally {
      clearTimeout(timer);
      this.hideBusy();
    }
  }

  // ── 배치 ────────────────────────────────────────
  private get dpr(): number {
    return window.devicePixelRatio || 1;
  }

  /** 타일 한 변의 twip. */
  private get tileTwips(): number {
    return Math.max(1, Math.round((TILE_PX * TWIPS_PER_PX) / (this.zoom * this.dpr)));
  }

  /** 타일 한 변의 CSS 픽셀. */
  private get tileCss(): number {
    return TILE_PX / this.dpr;
  }

  private get cssPerTwip(): number {
    return this.tileCss / this.tileTwips;
  }

  /** 문서 크기에 맞춰 스크롤 영역을 잡는다. 시트는 빈 자리도 눈금이 이어지게 화면만큼 채운다. */
  private layout(): void {
    const info = this.info;
    if (!info) return;
    // 여는 동안 다른 탭을 보고 있었으면 크기가 0이다 — 처음 보일 때 맞춘다.
    if (this.fitPending && this.scrollEl.clientWidth > 0) {
      this.fitPending = false;
      this.fitOnOpen();
    }
    let width = info.width * this.cssPerTwip;
    let height = info.height * this.cssPerTwip;
    if (info.docType === 'sheet') {
      width = Math.max(width, this.scrollEl.clientWidth);
      height = Math.max(height, this.scrollEl.clientHeight);
    }
    this.sheetEl.style.width = `${width}px`;
    this.sheetEl.style.height = `${height}px`;
    for (const el of [this.cornerEl, this.columnsEl, this.rowsEl]) el.hidden = info.docType !== 'sheet';
    this.drawOverlay();
    this.schedule();
  }

  /** 열 때 화면보다 넓은 문서·슬라이드는 맞춰 보여 준다. */
  private fitOnOpen(): void {
    const info = this.info;
    if (!info || info.docType === 'sheet') return;
    const wider = info.width / TWIPS_PER_PX > this.scrollEl.clientWidth;
    if (info.docType === 'slides' || wider) this.fit();
  }

  private fit(): void {
    const info = this.info;
    const { clientWidth, clientHeight } = this.scrollEl;
    if (!info || clientWidth === 0) return;
    if (info.docType === 'slides') {
      this.setZoom(
        Math.min((clientWidth * TWIPS_PER_PX) / info.width, (clientHeight * TWIPS_PER_PX) / info.height),
      );
    } else if (info.docType === 'text') {
      this.setZoom((clientWidth * TWIPS_PER_PX) / info.width);
    } else {
      this.setZoom(1);
    }
  }

  get zoomLevel(): number {
    return this.zoom;
  }

  setZoom(zoom: number): void {
    const next = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
    if (!this.info || Math.abs(next - this.zoom) < 0.001) return;
    const { scrollLeft, scrollTop, clientWidth, clientHeight } = this.scrollEl;
    const before = this.cssPerTwip;
    const cx = (scrollLeft + clientWidth / 2) / before;
    const cy = (scrollTop + clientHeight / 2) / before;
    const atTop = scrollTop === 0;
    this.zoom = next;
    this.resetTiles();
    this.layout();
    const after = this.cssPerTwip;
    this.scrollEl.scrollLeft = cx * after - clientWidth / 2;
    this.scrollEl.scrollTop = atTop ? 0 : cy * after - clientHeight / 2;
    this.statusCb?.();
  }

  private resetTiles(): void {
    this.generation += 1;
    for (const tile of this.tiles.values()) tile.canvas.remove();
    this.tiles.clear();
  }

  /** 창이 가려지면 requestAnimationFrame은 멎으므로 타이머로 모은다(에이전트가 여는 문서). */
  private schedule(): void {
    if (this.frame) return;
    this.frame = window.setTimeout(() => {
      this.frame = 0;
      this.update();
    }, 16);
  }

  /** 보이는 타일 자리를 만들고, 멀어진 것은 버리고, 그릴 것을 요청한다. */
  private update(): void {
    const info = this.info;
    const { scrollLeft, scrollTop, clientWidth, clientHeight } = this.scrollEl;
    if (!info || this.key === null || clientWidth === 0 || clientHeight === 0) return;
    const size = this.tileCss;
    const sheetW = this.sheetEl.offsetWidth;
    const sheetH = this.sheetEl.offsetHeight;
    // 화면보다 좁은 문서는 가운데 놓이므로 그만큼을 뺀다.
    const left = scrollLeft - this.sheetEl.offsetLeft;
    const top = scrollTop - this.sheetEl.offsetTop;
    const i0 = Math.max(0, Math.floor(left / size) - MARGIN_TILES);
    const j0 = Math.max(0, Math.floor(top / size) - MARGIN_TILES);
    const i1 = Math.min(Math.ceil(sheetW / size), Math.ceil((left + clientWidth) / size) + MARGIN_TILES);
    const j1 = Math.min(Math.ceil(sheetH / size), Math.ceil((top + clientHeight) / size) + MARGIN_TILES);

    for (const [id, tile] of this.tiles) {
      if (tile.i < i0 || tile.i >= i1 || tile.j < j0 || tile.j >= j1) {
        tile.canvas.remove();
        this.tiles.delete(id);
      }
    }
    for (let j = j0; j < j1; j += 1) {
      for (let i = i0; i < i1; i += 1) {
        const id = `${i},${j}`;
        if (this.tiles.has(id)) continue;
        const canvas = document.createElement('canvas');
        canvas.width = TILE_PX;
        canvas.height = TILE_PX;
        canvas.style.cssText = `left:${i * size}px;top:${j * size}px;width:${size}px;height:${size}px`;
        this.sheetEl.insertBefore(canvas, this.overlayEl);
        this.tiles.set(id, { i, j, canvas, painted: false, stale: true, inflight: false, failed: false });
      }
    }
    this.sendView();
    this.pump();
    this.reportStatus();
  }

  /** 화면 가운데에 가까운 타일부터 요청한다. */
  private pump(): void {
    if (this.key === null || this.tornDown) return;
    const size = this.tileCss;
    const cx = this.scrollEl.scrollLeft - this.sheetEl.offsetLeft + this.scrollEl.clientWidth / 2;
    const cy = this.scrollEl.scrollTop - this.sheetEl.offsetTop + this.scrollEl.clientHeight / 2;
    const distance = (tile: Tile) => Math.hypot((tile.i + 0.5) * size - cx, (tile.j + 0.5) * size - cy);
    const waiting = [...this.tiles.values()]
      .filter((tile) => tile.stale && !tile.inflight && !tile.failed)
      .sort((a, b) => distance(a) - distance(b));
    for (const tile of waiting) {
      if (this.inflight >= MAX_INFLIGHT) return;
      void this.paint(tile);
    }
    if (!this.firstPaintLogged && this.inflight === 0 && this.tiles.size > 0) {
      this.firstPaintLogged = true;
      this.hideBusy();
      const ms = Math.round(performance.now() - this.openedAt);
      void invoke('dw_log', { msg: `office_first_page ms=${ms} tiles=${this.tiles.size}` }).catch(() => {});
    }
  }

  private async paint(tile: Tile): Promise<void> {
    const { key, info, generation, tileTwips } = this;
    if (key === null || !info) return;
    tile.inflight = true;
    tile.stale = false;
    this.inflight += 1;
    try {
      const pixels = await officeTile(key, info.part, tile.i * tileTwips, tile.j * tileTwips, tileTwips);
      if (generation === this.generation) {
        const image = new ImageData(new Uint8ClampedArray(pixels), TILE_PX, TILE_PX);
        tile.canvas.getContext('2d')?.putImageData(image, 0, 0);
        tile.painted = true;
      }
    } catch (error) {
      tile.failed = true;
      void invoke('dw_log', { msg: `office_tile_failed ${String(error)}` }).catch(() => {});
    } finally {
      tile.inflight = false;
      this.inflight -= 1;
      this.pump();
    }
  }

  /** 엔진에 지금 배율과 보이는 영역을 알린다(스크롤이 멎으면 한 번). */
  private sendView(): void {
    if (this.viewTimer) clearTimeout(this.viewTimer);
    this.viewTimer = setTimeout(() => {
      this.viewTimer = null;
      if (this.key === null || this.tornDown) return;
      const k = this.cssPerTwip;
      const { scrollLeft, scrollTop, clientWidth, clientHeight } = this.scrollEl;
      const visible: Rect = [
        Math.max(0, Math.round(scrollLeft / k)),
        Math.max(0, Math.round(scrollTop / k)),
        Math.round(clientWidth / k),
        Math.round(clientHeight / k),
      ];
      void officeSetView(this.key, this.tileTwips, visible)
        .then(() => this.refreshHeaders())
        .catch(() => {});
    }, 80);
  }

  // ── 엔진 알림 ───────────────────────────────────
  private onEvent(event: OfficeEvent): void {
    switch (event.kind) {
      case 'size':
        if (this.infoTimer) clearTimeout(this.infoTimer);
        this.infoTimer = setTimeout(() => void this.reloadInfo(), 100);
        return;
      case 'tiles':
        this.invalidate(event.rect);
        if (this.info?.docType === 'sheet') this.refreshHeaders();
        return;
      case 'cursor':
        this.cursor = event.rect;
        this.drawOverlay();
        if (this.follow && this.cursorVisible) this.reveal(event.rect);
        return;
      case 'cursorVisible':
        this.cursorVisible = event.on;
        this.drawOverlay();
        return;
      case 'selection':
        this.selection = event.rects;
        this.drawOverlay();
        if (this.follow) this.reveal(event.rects[0] ?? null);
        return;
      case 'cell':
        this.cell = event.rect;
        this.drawOverlay();
        if (this.follow) this.reveal(event.rect);
        return;
      case 'graphic':
        this.graphic = event.rect;
        this.drawOverlay();
        return;
      case 'state': {
        const state = parseState(event.text);
        if (!state) return;
        this.states.set(state.command, state.value);
        if (state.command === '.uno:ModifiedStatus') {
          this.dirty.engineModified(state.value === 'true');
          this.reportDirty();
        }
        this.stateCb?.();
        return;
      }
      case 'notFound':
        this.findNote.textContent = t('찾는 글이 없습니다');
        return;
      case 'part':
        if (this.info && this.info.docType !== 'text' && event.part !== this.info.part) void this.reloadInfo();
        return;
    }
  }

  private invalidate(rect: Rect | null): void {
    const twips = this.tileTwips;
    for (const tile of this.tiles.values()) {
      if (rect) {
        const [x, y, w, h] = rect;
        const tx0 = tile.i * twips;
        const ty0 = tile.j * twips;
        if (x >= tx0 + twips || x + w <= tx0 || y >= ty0 + twips || y + h <= ty0) continue;
      }
      tile.stale = true;
      tile.failed = false;
    }
    this.pump();
  }

  private async reloadInfo(): Promise<void> {
    if (this.key === null || this.tornDown) return;
    const part = this.info?.part;
    try {
      this.info = await officeInfo(this.key);
    } catch {
      return;
    }
    if (part !== undefined && this.info.part !== part) this.switchedPart();
    this.layout();
    this.renderBar();
  }

  // ── 쪽·시트·슬라이드 ────────────────────────────
  async showPart(part: number): Promise<void> {
    const info = this.info;
    if (this.key === null || !info || part < 0 || part >= info.parts) return;
    if (info.docType === 'text') {
      const rect = info.pageRects[part];
      if (rect) this.scrollEl.scrollTop = Math.max(0, rect[1] * this.cssPerTwip - 8);
      return;
    }
    if (part === info.part) return;
    this.info = await this.withBusy(t('문서를 여는 중'), officeSetPart(this.key, part));
    this.switchedPart();
    this.scrollEl.scrollTo(0, 0);
    this.layout();
    this.renderBar();
    this.statusCb?.();
  }

  /** 그 이름의 시트를 열고 칸(`B7`)을 고른다. */
  async showCell(sheet: string, cell?: string): Promise<void> {
    const part = this.info?.partNames.indexOf(sheet) ?? -1;
    if (part < 0) return;
    await this.showPart(part);
    const at = cell?.match(/^([A-Z]+)([0-9]+)$/);
    if (!at) return;
    this.follow = true;
    this.send({ type: 'uno', command: '.uno:GoToCell', args: unoArgs({ ToPoint: ['string', '$' + at[1] + '$' + at[2]] }) });
  }

  /** 지금 보이는 쪽·시트·슬라이드(0부터). 글 문서는 화면 가운데가 걸친 쪽. */
  private currentPart(): number {
    const info = this.info;
    if (!info) return 0;
    if (info.docType !== 'text') return info.part;
    const middle = (this.scrollEl.scrollTop + this.scrollEl.clientHeight / 2) / this.cssPerTwip;
    const next = info.pageRects.findIndex((rect) => rect[1] > middle);
    return next < 0 ? Math.max(0, info.pageRects.length - 1) : Math.max(0, next - 1);
  }

  private renderBar(): void {
    const info = this.info;
    if (!info) return;
    this.barEl.replaceChildren();
    this.barEl.hidden = info.parts < 2;
    this.pager = null;
    if (this.barEl.hidden) return;
    if (info.docType === 'sheet') {
      info.partNames.forEach((name, i) => {
        const tab = document.createElement('button');
        tab.type = 'button';
        tab.className = 'office-part';
        tab.textContent = name;
        tab.classList.toggle('on', i === info.part);
        if (i === info.part) tab.setAttribute('aria-current', 'true');
        tab.addEventListener('click', () => void this.showPart(i));
        this.barEl.append(tab);
      });
      return;
    }
    const slides = info.docType !== 'text';
    const step = (label: string, side: 'prev' | 'next') => {
      const button = document.createElement('button');
      button.type = 'button';
      button.className = `tb-btn office-step-${side}`;
      button.title = label;
      button.setAttribute('aria-label', label);
      button.innerHTML = svg('chevron');
      button.addEventListener('click', () => void this.showPart(this.currentPart() + (side === 'prev' ? -1 : 1)));
      return button;
    };
    const prev = step(slides ? t('이전 슬라이드') : t('이전 쪽'), 'prev');
    const count = document.createElement('span');
    const next = step(slides ? t('다음 슬라이드') : t('다음 쪽'), 'next');
    this.pager = { prev, count, next };
    this.barEl.append(prev, count, next);
    this.updatePager();
  }

  private updatePager(): void {
    if (!this.pager || !this.info) return;
    const c = this.currentPart();
    this.pager.count.textContent = this.statusText();
    this.pager.prev.disabled = c <= 0;
    this.pager.next.disabled = c >= this.info.parts - 1;
  }

  /** 상태 막대에 적는 자리. */
  statusText(): string {
    const info = this.info;
    if (!info) return '';
    const c = this.currentPart() + 1;
    const vars = { c, t: info.parts };
    if (info.docType === 'sheet') return tx('시트 {c} / {t}', vars);
    if (info.docType === 'slides') return tx('슬라이드 {c} / {t}', vars);
    return tx('{c} / {t}쪽', vars);
  }

  /** 지금 쪽·시트·슬라이드(1부터)와 전체 수. 아직 모르면 null. 홈 화면의 "보던 곳"이 쓴다. */
  get position(): { part: number; parts: number } | null {
    return this.info ? { part: this.currentPart() + 1, parts: this.info.parts } : null;
  }

  onStatusChanged(cb: () => void): void {
    this.statusCb = cb;
  }

  private reportStatus(): void {
    const text = this.statusText();
    if (text === this.lastStatus) return;
    this.lastStatus = text;
    this.updatePager();
    this.statusCb?.();
  }

  // ── DocEditor ──────────────────────────────────
  /**
   * 저장할 바이트. name을 주면(다른 이름으로 저장) 그 확장자의 형식으로 낸다. 같은 계열의
   * 편집 형식(DOCX↔ODT 등)만 받고, 파일을 쓴 뒤 markSaved가 부르면 문서가 그 형식이 된다.
   */
  async exportBytes(name?: string): Promise<Uint8Array> {
    if (this.stoppedEl) throw new Error(STOPPED_FOR_AGENT);
    if (this.key === null) throw new Error('unsupported');
    let kind = this.kind;
    if (name !== undefined) {
      const wanted = extensionOf(name);
      // 계열을 건너는 형식(HWPX)은 엔진이 쓰지 못한다(export.ts가 바꾼다).
      if (!(saveAsFormats(this.kind) as string[]).includes(wanted) || familyOf(wanted) !== familyOf(this.kind)) {
        throw new Error('format-mismatch');
      }
      kind = wanted as OfficeKind;
    }
    this.saveMark = this.dirty.mark();
    this.exported = await this.convert(kind, t('저장하는 중'));
    this.pending = name === undefined ? null : { kind, name: name.slice(Math.max(name.lastIndexOf('/'), name.lastIndexOf('\\')) + 1) };
    return this.exported;
  }

  /** 지금 내용을 `format`으로 바꾼 바이트. 문서와 그 저장 표시는 바뀌지 않는다. */
  async convert(format: OfficeExportFormat, busy = t('내보내는 중')): Promise<Uint8Array> {
    if (this.stoppedEl) throw new Error(STOPPED_FOR_AGENT);
    if (this.key === null) throw new Error('unsupported');
    const bytes = await this.withBusy(busy, officeExport(this.key, format));
    this.noteExport();
    return new Uint8Array(bytes);
  }

  async exportPdf(path: string): Promise<void> {
    if (this.key === null) throw new Error('unsupported');
    await this.withBusy(t('PDF로 내보내는 중'), officeExportPdf(this.key, path));
  }

  /** 슬라이드는 화면 비율이라 프린터 용지에 맞추고, 나머지는 문서의 용지 크기로 인쇄한다. */
  async print(): Promise<boolean> {
    if (this.key === null) throw new Error('unsupported');
    return officePrint(this.key, this.docType !== 'slides');
  }

  // ── 에이전트(MCP) ───────────────────────────────
  /** 사람이든 에이전트든 문서를 고칠 때마다 커지는 번호(HWP의 changeSeq 자리). */
  get changeSeq(): number {
    return this.dirty.mark() + this.historyMoves;
  }

  onContentChanged(cb: () => void): void {
    this.contentCbs.push(cb);
  }

  private contentChanged(): void {
    for (const cb of this.contentCbs) cb();
  }

  async agentCall(
    name: string,
    input: object,
    apply: boolean,
  ): Promise<OfficeAgentReply & { changeSeqBefore: number; changeSeqAfter: number }> {
    if (this.stoppedEl) throw new Error(STOPPED_FOR_AGENT);
    if (this.key === null) throw new Error(openErrorForAgent(this.openError));
    const changeSeqBefore = this.changeSeq;
    const reply = await officeAgent(this.key, name, input, apply).catch(forAgent);
    if (reply.applied) {
      this.dirty.edited();
      this.reportDirty();
      this.contentChanged();
      // 시트·슬라이드를 옮겼거나 크기가 바뀌었을 수 있다.
      await this.reloadInfo();
      this.invalidate(null);
    }
    const changeSeqAfter = this.changeSeq;
    if (reply.applied) this.writes.set(changeSeqAfter, reply.undoSteps);
    return { ...reply, changeSeqBefore, changeSeqAfter };
  }

  get undoEpoch(): number {
    return this.exportEpoch;
  }

  /** LibreOffice는 슬라이드를 내보내며 undo 항목을 더한다(글·시트는 아니다). */
  private noteExport(): void {
    if (this.info?.docType !== 'slides') return;
    this.exportEpoch += 1;
    this.contentChanged();
  }

  agentSteps(changeSeqAfter: number): number {
    return this.writes.get(changeSeqAfter) ?? 1;
  }

  /** 에이전트의 쓰기 하나(undo `steps`단계)를 되돌린다. */
  async agentUndo(steps: number): Promise<void> {
    for (let i = 0; i < steps; i += 1) this.send({ type: 'uno', command: '.uno:Undo' });
    await this.reloadInfo();
  }

  /** 지금 내용의 바이트(저장 표시는 건드리지 않는다). */
  async snapshotBytes(): Promise<Uint8Array> {
    if (this.key === null) throw new Error('unsupported');
    const bytes = await officeExport(this.key, this.kind);
    this.noteExport();
    return new Uint8Array(bytes);
  }

  /** 사본을 같은 탭에 다시 싣는다. 저장하기 전까지 바뀐 문서다. */
  async restore(bytes: Uint8Array, name: string): Promise<void> {
    const old = this.key;
    const { key, info } = await officeOpen(bytes, loadName(bytes, name));
    this.diagramRisk = false;
    this.attach(key, info);
    this.clearStopped();
    if (old !== null) await officeClose(old).catch(() => {});
    this.clearOverlay();
    this.dirty.hold();
    this.lost = false;
    this.reportDirty();
    this.contentChanged();
    this.resetTiles();
    this.layout();
    this.renderBar();
  }

  holdDirty(): void {
    this.dirty.hold();
    this.reportDirty();
    this.contentChanged();
  }

  get loadFailed(): boolean {
    return this.openError !== '' || this.key === null;
  }

  /** 엔진이 멈춰 내용이 없는 동안. */
  get contentLost(): boolean {
    return this.lost;
  }

  draftSeq(): string {
    return `${this.changeSeq}:${this.drags}`;
  }

  draftBusy(): boolean {
    return this.key === null || this.composing || this.dragging;
  }

  /**
   * Calc는 내보낼 때 입력 중인 셀을 확정해, 이어서 친 글자가 그 셀을 덮는다.
   * 커서가 보이면 셀 편집 중이다. 그 알림이 오기 전의 틈은 방금 보낸 입력으로 본다.
   */
  draftEditing(): boolean {
    if (this.kind !== 'xlsx' && this.kind !== 'ods') return false;
    return this.cursorVisible || performance.now() - this.sentAt < 1500;
  }

  /** 슬라이드는 ODP로 뜬다(slide-draft.ts). */
  async draftBytes(): Promise<Uint8Array> {
    if (this.info?.docType !== 'slides') return this.snapshotBytes();
    if (this.key === null) throw new Error('unsupported');
    return new Uint8Array(await officeExport(this.key, 'odp'));
  }

  /** 되살린 PPTX가 ODP 보관본에서 왔다: 모양 일부가 원본과 다를 수 있다. 저장하면 끝난다. */
  get throughOdp(): boolean {
    return this.kind !== 'odp' && this.saved !== null && isOdp(this.saved);
  }

  /** 원본 파일 자리에 되살렸다. `original`은 그 파일의 내용이다. */
  noteOriginal(original: Uint8Array): void {
    this.diagramRisk = this.throughOdp && hasDiagram(original);
  }

  /** 원본에 쓰기 전에 사람에게 물어야 하는가. */
  get savingLosesDiagrams(): boolean {
    return this.diagramRisk;
  }

  acceptDiagramLoss(): void {
    this.diagramRisk = false;
  }

  /** 쪽·시트·슬라이드(1부터)의 PNG(base64). */
  async renderPage(page: number): Promise<{ png: string; page: number; pages: number }> {
    if (this.stoppedEl) throw new Error(STOPPED_FOR_AGENT);
    if (this.key === null) throw new Error(openErrorForAgent(this.openError));
    return officePagePng(this.key, page).catch(forAgent);
  }

  private settleLoad: () => void = () => {};
  private readonly loaded = new Promise<void>((resolve) => {
    this.settleLoad = resolve;
  });

  /** 열린 문서의 엔진 키. 열지 못했으면 null. */
  get docKey(): number | null {
    return this.key;
  }

  isDirty(): boolean {
    return this.dirty.dirty;
  }

  onDirty(cb: () => void): void {
    this.dirtyCb = cb;
  }

  markSaved(): void {
    // 파일에 쓴 바이트가 다시 여는 자리가 된다(뒤에 친 것이 있어도).
    if (this.exported) this.saved = this.exported;
    if (this.pending) {
      ({ kind: this.kind, name: this.name } = this.pending);
      this.pending = null;
    }
    this.diagramRisk = false;
    // 저장 바이트를 뜬 뒤에 친 것이 있으면 바뀜을 그대로 둔다.
    if (!this.dirty.saved(this.saveMark)) return;
    this.send({ type: 'uno', command: '.uno:Modified', args: unoArgs({ Modified: ['boolean', false] }) });
    this.reportDirty();
  }

  undo(): void {
    this.history('undo', '.uno:Undo');
  }

  redo(): void {
    this.history('redo', '.uno:Redo');
  }

  private history(native: 'undo' | 'redo', command: string): void {
    // 찾기 칸에서의 ⌘Z는 적던 글을 되돌린다.
    if (document.activeElement === this.findInput) document.execCommand(native);
    else this.send({ type: 'uno', command });
  }

  exec(command: EditorCommand): void {
    if (command === 'zoom-in') this.setZoom(this.zoom * ZOOM_STEP);
    else if (command === 'zoom-out') this.setZoom(this.zoom / ZOOM_STEP);
    else if (command === 'zoom-actual') this.setZoom(1);
    else if (command === 'zoom-fit') this.fit();
    else this.run(command);
  }

  /** 앱 명령(메뉴·도구 막대). 이 문서에 없는 명령이면 false. */
  run(id: string): boolean {
    if (id === 'find' || id === 'find-dialog') {
      this.openFind();
      return true;
    }
    if (id === 'cut' || id === 'copy' || id === 'paste') {
      void this.clipboard(id);
      return true;
    }
    const command = (this.info?.docType === 'sheet' ? SHEET_UNO[id] : undefined) ?? UNO[id];
    if (!command) return false;
    this.send({ type: 'uno', command });
    this.focus();
    return true;
  }

  setFont(name: string): void {
    this.send({ type: 'uno', command: '.uno:CharFontName', args: unoArgs({ 'CharFontName.FamilyName': ['string', name] }) });
    this.focus();
  }

  setFontSize(pt: number): void {
    this.send({ type: 'uno', command: '.uno:FontHeight', args: unoArgs({ 'FontHeight.Height': ['float', pt] }) });
    this.focus();
  }

  insertTable(rows: number, columns: number): void {
    this.send({ type: 'uno', command: '.uno:InsertTable', args: unoArgs({ Columns: ['long', columns], Rows: ['long', rows] }) });
    this.focus();
  }

  onStateChanged(cb: () => void): void {
    this.stateCb = cb;
  }

  get docType(): OfficeInfo['docType'] | null {
    return this.info?.docType ?? null;
  }

  focus(): void {
    this.imeEl.focus({ preventScroll: true });
  }

  // ── 입력 ────────────────────────────────────────
  private send(...inputs: OfficeInput[]): void {
    if (this.key === null || this.tornDown || inputs.length === 0) return;
    this.sentAt = performance.now();
    if (inputs.some(mayEdit)) {
      this.dirty.edited();
      this.reportDirty();
      this.contentChanged();
    } else {
      const move = inputs.find((i) => i.type === 'uno' && (i.command === '.uno:Undo' || i.command === '.uno:Redo'));
      if (move?.type === 'uno') {
        this.historyMoves += 1;
        this.dirty.historyMoved(this.info?.docType === 'slides', this.states.get(move.command));
        this.reportDirty();
        this.contentChanged();
      }
    }
    void officeInput(this.key, inputs).catch((error) => {
      void invoke('dw_log', { msg: `office_input_failed ${String(error)}` }).catch(() => {});
    });
  }

  private reportDirty(): void {
    if (this.shownDirty === this.dirty.dirty) return;
    this.shownDirty = this.dirty.dirty;
    this.dirtyCb?.();
  }

  private bindInput(): void {
    const ime = this.imeEl;
    ime.addEventListener('keydown', (e) => {
      if (!this.info) return;
      const paging = e.key === 'PageDown' || e.key === 'PageUp';
      // 글을 고치는 중이 아니면 PageUp·PageDown은 슬라이드를 넘긴다.
      if (paging && this.info.docType === 'slides' && !this.cursorShown) {
        e.preventDefault();
        void this.showPart(this.info.part + (e.key === 'PageDown' ? 1 : -1));
        return;
      }
      const input = keyInput(e);
      if (!input) return;
      e.preventDefault();
      this.follow = true;
      this.send(input);
    });
    ime.addEventListener('compositionstart', () => {
      this.composing = true;
    });
    ime.addEventListener('compositionupdate', (e) => {
      this.follow = true;
      this.send(...composingInputs(e.data));
    });
    ime.addEventListener('compositionend', (e) => {
      this.composing = false;
      this.send(...composedInputs(e.data));
      ime.value = '';
    });
    ime.addEventListener('input', (e) => {
      const event = e as InputEvent;
      if (this.composing || event.isComposing) return;
      this.follow = true;
      this.send(...inputEventInputs(event.inputType, event.data));
      ime.value = '';
    });
    // 입력 칸은 비어 있어도 메뉴의 복사·오려두기가 사건을 내게 한다.
    for (const name of ['beforecopy', 'beforecut'] as const) ime.addEventListener(name, (e) => e.preventDefault());
    ime.addEventListener('copy', (e) => {
      e.preventDefault();
      void this.clipboard('copy');
    });
    ime.addEventListener('cut', (e) => {
      e.preventDefault();
      void this.clipboard('cut');
    });
    ime.addEventListener('paste', (e) => {
      e.preventDefault();
      const data = e.clipboardData;
      if (data) void this.pasteData(data.getData('text/plain'), data.getData('text/html'));
    });

    this.sheetEl.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || !this.info) return;
      e.preventDefault();
      this.focus();
      this.follow = false;
      this.dragging = true;
      this.dragged = false;
      this.mouse(0, e, e.detail);
    });
    const move = (e: MouseEvent) => {
      if (!this.dragging || this.dragFrame) return;
      this.dragFrame = window.setTimeout(() => {
        this.dragFrame = 0;
        if (this.dragging) {
          this.dragged = true;
          this.mouse(2, e, 1);
        }
      }, 16);
    };
    const up = (e: MouseEvent) => {
      if (!this.dragging) return;
      this.dragging = false;
      if (this.dragged) this.drags += 1;
      this.mouse(1, e, Math.max(1, e.detail));
    };
    window.addEventListener('mousemove', move);
    window.addEventListener('mouseup', up);
    const offAway = onAway(() => {
      if (this.dragged && this.dragging) this.drags += 1;
      this.dragging = false;
      this.composing = false;
    });
    ime.addEventListener('blur', () => (this.composing = false));
    this.offWindow = () => {
      offAway();
      window.removeEventListener('mousemove', move);
      window.removeEventListener('mouseup', up);
    };
  }

  private mouse(kind: number, e: MouseEvent, count: number): void {
    const box = this.sheetEl.getBoundingClientRect();
    const k = this.cssPerTwip;
    this.send({
      type: 'mouse',
      kind,
      x: Math.max(0, Math.round((e.clientX - box.left) / k)),
      y: Math.max(0, Math.round((e.clientY - box.top) / k)),
      count,
      buttons: 1,
      modifier: modifierBits(e),
    });
  }

  // ── 클립보드 ────────────────────────────────────
  async clipboard(action: 'cut' | 'copy' | 'paste'): Promise<void> {
    if (this.key === null) return;
    try {
      if (action === 'paste') {
        // ⌘V와 같은 paste 사건을 입력 칸에 낸다(아래 'paste' 처리가 서식까지 붙인다).
        this.focus();
        nativePaste();
        return;
      }
      // 사용자 동작 안에서 바로 write를 불러야 하므로 내용은 약속으로 넘긴다.
      const copied = officeCopy(this.key).then((result) => {
        this.copied = result.text;
        if (result.text) this.send({ type: 'uno', command: action === 'cut' ? '.uno:Cut' : '.uno:Copy' });
        return result;
      });
      const blob = (type: string, pick: (r: { text: string; html: string }) => string) =>
        copied.then((r) => {
          if (!r.text) throw new Error('empty');
          return new Blob([pick(r)], { type });
        });
      await navigator.clipboard.write([
        new ClipboardItem({
          'text/plain': blob('text/plain', (r) => r.text),
          'text/html': blob('text/html', (r) => r.html),
        }),
      ]);
    } catch (error) {
      void invoke('dw_log', { msg: `office_clipboard ${action} ${String(error)}` }).catch(() => {});
    }
  }

  private async pasteData(text: string, html: string): Promise<void> {
    if (this.key === null || (!text && !html)) return;
    this.follow = true;
    if (text && text === this.copied) {
      this.send({ type: 'uno', command: '.uno:Paste' });
      return;
    }
    this.dirty.edited();
    this.reportDirty();
    this.contentChanged();
    const sheet = this.info?.docType === 'sheet';
    const work =
      html && !sheet
        ? officePaste(this.key, 'text/html', dropInvisibleColors(html))
        : officePaste(this.key, 'text/plain;charset=utf-8', text);
    await this.withBusy(t('붙이는 중'), work).catch((error) => {
      void invoke('dw_log', { msg: `office_paste_failed ${String(error)}` }).catch(() => {});
    });
  }

  // ── 덧그림 ──────────────────────────────────────
  private get cursorShown(): boolean {
    return this.cursorVisible && this.cursor !== null;
  }

  private box(rect: Rect, className: string): HTMLElement {
    const k = this.cssPerTwip;
    const el = document.createElement('div');
    el.className = className;
    const [x, y, w, h] = rect;
    el.style.cssText = `left:${x * k}px;top:${y * k}px;width:${w * k}px;height:${h * k}px`;
    return el;
  }

  private drawOverlay(): void {
    const parts = this.selection.map((rect) => this.box(rect, 'office-selection'));
    if (this.cell) parts.push(this.box(this.cell, 'office-cell'));
    if (this.graphic) parts.push(this.box(this.graphic, 'office-graphic'));
    if (this.cursorShown) {
      parts.push(this.box(this.cursor!, 'office-cursor'));
      const k = this.cssPerTwip;
      // IME 후보 창이 커서 곁에 뜨게 입력 칸을 옮긴다.
      this.imeEl.style.left = `${this.cursor![0] * k}px`;
      this.imeEl.style.top = `${this.cursor![1] * k}px`;
      this.imeEl.style.height = `${Math.max(1, this.cursor![3] * k)}px`;
    } else if (this.cell) {
      const k = this.cssPerTwip;
      this.imeEl.style.left = `${this.cell[0] * k}px`;
      this.imeEl.style.top = `${this.cell[1] * k}px`;
    }
    this.overlayEl.replaceChildren(...parts);
  }

  private reveal(rect: Rect | null): void {
    if (!rect) return;
    const k = this.cssPerTwip;
    const [x, y, w, h] = rect.map((v) => v * k);
    const view = this.scrollEl;
    const left = x + this.sheetEl.offsetLeft;
    const top = y + this.sheetEl.offsetTop;
    if (top < view.scrollTop) view.scrollTop = top - 8;
    else if (top + h > view.scrollTop + view.clientHeight) view.scrollTop = top + h - view.clientHeight + 8;
    if (left < view.scrollLeft) view.scrollLeft = left - 8;
    else if (left + Math.min(w, view.clientWidth) > view.scrollLeft + view.clientWidth) {
      view.scrollLeft = left + Math.min(w, view.clientWidth) - view.clientWidth + 8;
    }
  }

  /** 시트·슬라이드가 바뀌면 덧그림은 새 알림이 올 때까지 지운다. */
  private switchedPart(): void {
    this.resetTiles();
    this.cursor = null;
    this.selection = [];
    this.cell = null;
    this.graphic = null;
    this.drawOverlay();
  }

  // ── 시트 머리글 ─────────────────────────────────
  private refreshHeaders(): void {
    if (this.info?.docType !== 'sheet') return;
    if (this.headerTimer) clearTimeout(this.headerTimer);
    this.headerTimer = setTimeout(() => {
      this.headerTimer = null;
      if (this.key === null || this.tornDown) return;
      const k = this.cssPerTwip;
      const { scrollLeft, scrollTop, clientWidth, clientHeight } = this.scrollEl;
      const query = [
        `x=${Math.round(scrollLeft / k)}`,
        `y=${Math.round(scrollTop / k)}`,
        `width=${Math.round(clientWidth / k)}`,
        `height=${Math.round(clientHeight / k)}`,
      ].join('&');
      void officeValues(this.key, `.uno:ViewRowColumnHeaders?${query}`)
        .then((json) => {
          this.headers = parseHeaders(json);
          this.drawHeaders();
        })
        .catch(() => {});
    }, 120);
  }

  private drawHeaders(): void {
    if (this.info?.docType !== 'sheet') return;
    // 엔진 픽셀은 타일 픽셀이다.
    const k = 1 / this.dpr;
    const draw = (host: HTMLElement, list: Header[], scroll: number, place: (s: number, l: number) => string) => {
      host.replaceChildren(
        ...list.map((header) => {
          const el = document.createElement('div');
          el.className = 'office-header';
          el.textContent = header.label;
          el.style.cssText = place(header.start * k - scroll, (header.end - header.start) * k);
          return el;
        }),
      );
    };
    draw(this.columnsEl, this.headers.columns, this.scrollEl.scrollLeft, (s, l) => `left:${s}px;width:${l}px`);
    draw(this.rowsEl, this.headers.rows, this.scrollEl.scrollTop, (s, l) => `top:${s}px;height:${l}px`);
  }

  // ── 찾기 ────────────────────────────────────────
  private buildFind(): void {
    this.findInput.className = 'office-find-input';
    this.findInput.placeholder = t('찾을 말');
    this.findInput.setAttribute('aria-label', t('찾을 말'));
    this.findNote.className = 'office-find-note';
    this.findNote.setAttribute('role', 'status');
    const button = (label: string, className: string, icon: string, run: () => void) => {
      const el = document.createElement('button');
      el.type = 'button';
      el.className = `tb-btn ${className}`;
      el.title = label;
      el.setAttribute('aria-label', label);
      el.innerHTML = svg(icon);
      el.addEventListener('click', run);
      return el;
    };
    this.findEl.append(
      this.findInput,
      button(t('이전 찾기'), 'office-find-prev', 'chevron', () => this.search(true)),
      button(t('다음 찾기'), 'office-find-next', 'chevron', () => this.search(false)),
      this.findNote,
      button(t('닫기'), 'office-find-close', 'close', () => this.closeFind()),
    );
    this.findInput.addEventListener('input', () => (this.findNote.textContent = ''));
    this.findInput.addEventListener('keydown', (e) => {
      if (e.isComposing) return;
      if (e.key === 'Enter') this.search(e.shiftKey);
      else if (e.key === 'Escape') this.closeFind();
      else return;
      e.preventDefault();
    });
  }

  private openFind(): void {
    this.findEl.hidden = false;
    this.findInput.focus();
    this.findInput.select();
  }

  private closeFind(): void {
    this.findEl.hidden = true;
    this.findNote.textContent = '';
    this.focus();
  }

  private search(backward: boolean): void {
    const text = this.findInput.value;
    if (!text) return;
    this.findNote.textContent = '';
    this.follow = true;
    this.send(searchInput(text, backward));
  }

  /** 글 문서에서 그 글이 처음 나오는 곳을 골라 보여 준다. */
  showText(text: string): void {
    if (this.info?.docType !== 'text' || !text) return;
    this.follow = true;
    this.send({ type: 'uno', command: '.uno:GoToStartOfDoc' }, searchInput(text, false));
  }

  destroy(): void {
    this.tornDown = true;
    this.observer.disconnect();
    this.offStopped();
    this.offWindow?.();
    if (this.headerTimer) clearTimeout(this.headerTimer);
    if (this.dragFrame) clearTimeout(this.dragFrame);
    if (this.frame) clearTimeout(this.frame);
    if (this.viewTimer) clearTimeout(this.viewTimer);
    if (this.infoTimer) clearTimeout(this.infoTimer);
    this.offEvents?.();
    if (this.key !== null) void officeClose(this.key).catch(() => {});
    this.key = null;
    this.tiles.clear();
    this.container.remove();
  }
}
