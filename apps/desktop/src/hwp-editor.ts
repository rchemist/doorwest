// HWP·HWPX 편집기. 편집은 rhwp studio(웹뷰 안 iframe)가 하고, 앱은 어댑터(src/hwp-sdk.ts)로만
// 이야기한다. SDK가 vendor에 없으면 화면에 알리고 조용히 열기를 마친다(빌드·실행은 계속 된다).
//
// dirty 추적: studio의 onContentChanged(사람 편집 포함, 250ms 스로틀)로 따라 간다 — 폴링 없음.
// 저장·문서 로드의 dirty 해제도 같은 이벤트(reason host-save/document-load)로 온다.
import { invoke } from '@tauri-apps/api/core';
import { parseHits, pickHit, searchTerms, type Place, type Side } from './compare-text';
import type { DocEditor, EditorCommand } from './editors';
import {
  agentToolsOf,
  createHwpStudio,
  execStudio,
  resolveHwpctrl,
  type StudioFormatState,
  type StudioInstance,
} from './hwp-sdk';
import { t } from './i18n';
import { nativePaste } from './native-paste';
import { routePaste } from './paste-route';
import { settleSaved } from './save-mark';
import { clearWithin } from './studio-cache';

/** 앱 수준 명령 → studio 커맨드 아이디(~/dev/rhwp-src/rhwp-studio/src/command의 등록 아이디 그대로).
 * 대화상자를 여는 것(찾기)은 따로 표시한다. 실제 크기는 studio의 100% 배율 커맨드. */
const APP_COMMANDS: Partial<Record<EditorCommand, string>> = {
  'zoom-in': 'view:zoom-in',
  'zoom-out': 'view:zoom-out',
  'zoom-actual': 'view:zoom-100',
  'zoom-fit': 'view:zoom-fit-page',
  bold: 'format:bold',
  italic: 'format:italic',
  underline: 'format:underline',
  'align-left': 'format:align-left',
  'align-center': 'format:align-center',
  'align-right': 'format:align-right',
  'size-up': 'format:font-size-increase',
  'size-down': 'format:font-size-decrease',
};
const FIND_COMMAND = 'edit:find';

let staleStudio: Promise<void> | null = null;
/** 앱을 띄운 동안 한 번만. 편집기 여럿(예비 편집기 포함)이 같은 약속을 기다린다. */
function dropStaleStudio(): Promise<void> {
  return (staleStudio ??= clearWithin(
    {
      workers: 'serviceWorker' in navigator ? navigator.serviceWorker : undefined,
      caches: 'caches' in window ? window.caches : undefined,
    },
    (msg) => void invoke('dw_log', { msg }).catch(() => {}),
  ));
}

export class HwpEditor implements DocEditor {
  readonly container: HTMLElement;
  private studio: StudioInstance | null = null;
  private showTurn = 0;
  private dirty = false;
  /** 아직 저장하지 않았는데 studio는 깨끗하다고 여김(restore로 다시 실음, 저장 알림 중에 고침). 따로 든다. */
  private restored = false;
  private dirtyCb: (() => void) | null = null;
  private hostShortcutCb: ((commandId: string) => void) | null = null;
  private exportFormat: 'hwp' | 'hwpx' = 'hwp';
  /** destroy 뒤에도 load가 계속되면(부팅 중 탭 닫기) 새로 만든 studio를 바로 치운다. */
  private tornDown = false;
  private booting: Promise<StudioInstance | null> | null = null;
  /** 화면에 보이는 쪽(1부터)과 쪽 수. page-nav-v1 알림으로 따라간다. 모르면 null. */
  private visible: { page: number; pageCount: number } | null = null;
  private pageCbs = new Set<(page: number, pageCount: number) => void>();
  private contentCbs = new Set<() => void>();
  private interactionCbs = new Set<() => void>();
  private settleLoad!: () => void;
  private readonly loaded = new Promise<void>((resolve) => (this.settleLoad = resolve));
  private savedNotice: Promise<unknown> = Promise.resolve();
  /** 뽑은 바이트 → 뽑기 직전의 편집 번호(save-mark.ts). 저장하는 사이 AI 변경 기록도 바이트를
   * 뽑으므로 마지막 번호 하나만 들면 저장분의 것이 아닐 수 있다. */
  private readonly exportedAt = new WeakMap<Uint8Array, number | null>();

  constructor() {
    this.container = document.createElement('div');
    this.container.className = 'hwp-host';
    this.container.tabIndex = -1;
  }

  /** studio 부팅(iframe·wasm). 문서 없이 미리 불러 둘 수 있다 — 성공하면 한 번만 돈다. */
  boot(): Promise<StudioInstance | null> {
    // 실패는 붙들지 않는다: 예비 편집기의 부팅이 실패했어도 문서를 열 때 한 번 더 띄운다.
    // 옛 빌드의 service worker가 새 studio 대신 옛것을 내주지 않게, iframe을 만들기 전에 지운다.
    this.booting ??= dropStaleStudio().then(() => createHwpStudio(this.container)).then((studio) => {
      if (!studio) this.booting = null;
      return studio;
    });
    return this.booting;
  }

  /** load가 끝날 때까지(성공·실패 모두) 기다린다. 실패면 studioInstance가 null이다. */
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
    this.setFormatFor(name);
    const t0 = performance.now();
    const studio = await this.boot();
    const tStudio = performance.now();
    if (this.tornDown) {
      studio?.destroy();
      return;
    }
    this.studio = studio;
    if (!this.studio) {
      this.showUnavailable();
      return;
    }
    this.routeStudioPaste();
    this.watchInteraction();
    // 보이는 쪽은 로드 직후 첫 알림부터 받아야 하므로 loadFile 앞에서 구독한다.
    try {
      this.studio.onPageChanged((event) => {
        this.visible = { page: event.page + 1, pageCount: event.pageCount };
        for (const cb of this.pageCbs) cb(event.page + 1, event.pageCount);
      });
    } catch {
      // page-nav-v1이 없는 studio — 쪽 목록은 캐럿 쪽으로 대신한다.
    }
    try {
      // 임베드에서는 안내창(검증·글꼴 감지)이 loadFile 응답을 잠그지 않게 억제한다(SDK 기본값).
      await this.studio.loadFile(bytes, name, { skipUnsavedGuard: true, suppressDialogs: true });
    } catch (error) {
      const text = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
      void invoke('dw_log', { msg: `hwp_load_failed ${text}` }).catch(() => {});
      this.showUnavailable();
      return;
    }
    const tLoad = performance.now();
    void invoke('dw_log', {
      msg: `hwp_load studio_ms=${Math.round(tStudio - t0)} load_ms=${Math.round(tLoad - tStudio)} bytes=${bytes.length}`,
    }).catch(() => {});
    if (this.tornDown) return;
    // 사람 편집·에이전트 편집·저장/로드 초기화 전부 여기로 온다(250ms 스로틀).
    this.studio.onContentChanged((event) => {
      if (event.dirty) this.markDirty();
      else if (!this.restored) this.clearDirty();
      for (const cb of this.contentCbs) cb();
    });
    // 네이티브 메뉴 가속기와 같은 수명주기 단축키 — studio가 가로채 여기로 넘긴다.
    this.studio.onHostShortcut((event) => {
      this.hostShortcutCb?.(event.commandId);
    });
    if (this.dirty) this.markDirty();
  }

  /** studio 안의 붙이기(도구 막대·오른쪽 클릭 메뉴)를 ⌘V와 같은 길로 보낸다. */
  private routeStudioPaste(): void {
    const frame = this.studio?.element;
    const doc = frame?.contentDocument;
    if (!frame || !doc) return;
    // studio가 자기 입력 칸에 초점을 둔 뒤 부른다. 바깥 문서의 초점도 iframe에 있어야 한다.
    routePaste(doc, () => {
      frame.focus();
      nativePaste();
    });
  }

  /** iframe 안의 누름·키 뗌은 바깥 문서에 오지 않으므로 그 문서에서 듣는다(선택이 바뀌는 때). */
  private watchInteraction(): void {
    const doc = this.studio?.element?.contentDocument;
    if (!doc) return;
    const notify = (): void => {
      for (const cb of this.interactionCbs) cb();
    };
    doc.addEventListener('pointerup', notify, true);
    doc.addEventListener('keyup', notify, true);
  }

  /** 편집기 안에서 누르거나 키를 뗄 때 부른다. */
  onInteraction(cb: () => void): void {
    this.interactionCbs.add(cb);
  }

  private markDirty(): void {
    if (this.dirty) return;
    this.dirty = true;
    this.dirtyCb?.();
  }

  private clearDirty(): void {
    if (!this.dirty) return;
    this.dirty = false;
    this.dirtyCb?.();
  }

  private showUnavailable(): void {
    this.container.replaceChildren();
    const msg = document.createElement('div');
    msg.className = 'viewer-empty';
    msg.textContent = t('편집기 구성 요소를 읽지 못했습니다');
    this.container.append(msg);
    this.studio = null;
  }

  /** 열린 studio에 사본을 다시 싣는다(AI 변경 "모두 되돌리기"). 파일과 다를 수 있어 미저장으로 둔다. */
  async restore(bytes: Uint8Array, name: string): Promise<void> {
    if (!this.studio) throw new Error('studio-missing');
    this.restored = true;
    await this.studio.loadFile(bytes, name, { skipUnsavedGuard: true, suppressDialogs: true });
    this.markDirty();
  }

  /** 파일 이름의 확장자로 저장 형식을 정한다. */
  setFormatFor(name: string): void {
    this.exportFormat = name.toLowerCase().endsWith('.hwpx') ? 'hwpx' : 'hwp';
  }

  /** name을 주면 그 확장자의 형식으로 내보낸다(다른 이름으로 저장). */
  async exportBytes(name?: string): Promise<Uint8Array> {
    const format = name === undefined ? this.exportFormat : name.toLowerCase().endsWith('.hwpx') ? 'hwpx' : 'hwp';
    const ctrl = this.studio ? resolveHwpctrl(this.studio) : null;
    if (!ctrl) throw new Error('hwpctrl-export-missing');
    const revision = await this.revision();
    const bytes = await ctrl.exportBytes(format);
    this.exportedAt.set(bytes, revision);
    return bytes;
  }

  isDirty(): boolean {
    return this.dirty;
  }

  /** 250ms 늦게 오는 알림을 기다리지 않고 studio에 직접 묻는다(닫기 판정). */
  async isDirtyNow(): Promise<boolean> {
    if (!this.studio || this.restored) return this.dirty;
    await this.savedNotice;
    return (await this.studio.getDocumentState()).dirty;
  }

  onDirty(cb: () => void): void {
    this.dirtyCb = cb;
  }

  onHostShortcut(cb: (commandId: string) => void): void {
    this.hostShortcutCb = cb;
  }

  /** 편집마다 늘어나는 번호. 문서를 내보내지 않고 읽는 값이다. 못 읽으면 null. */
  private async revision(): Promise<number | null> {
    try {
      const seq = (await this.studio?.getSelectionContext())?.changeSeq;
      return typeof seq === 'number' ? seq : null;
    } catch {
      return null;
    }
  }

  /** 파일을 쓴 뒤 그 바이트로 부른다. 쓰는 동안 고친 것이 있으면 바뀜을 남긴다. */
  markSaved(saved: Uint8Array): Promise<void> {
    const studio = this.studio;
    if (!studio) return Promise.resolve();
    const settled = settleSaved({
      exported: this.exportedAt.get(saved) ?? null,
      revision: () => this.revision(),
      // studio의 dirty 해제·draft 정리 통지. capability가 없어 실패해도 앱 dirty는 정리한다.
      notify: () => studio.notifySaved().catch(() => {}),
    }).then((outcome) => {
      if (outcome === 'clean') {
        this.restored = false;
        this.clearDirty();
        return;
      }
      // studio가 깨끗하다고 여기는 때에도 다음 저장까지 바뀜을 붙든다.
      if (outcome === 'edited-late') this.restored = true;
      this.markDirty();
    });
    this.savedNotice = settled;
    return settled;
  }

  undo(): void {
    if (!this.studio) return;
    const ctrl = resolveHwpctrl(this.studio);
    if (ctrl) void ctrl.undo().catch(() => {});
  }

  redo(): void {
    if (!this.studio) return;
    const ctrl = resolveHwpctrl(this.studio);
    if (ctrl) void ctrl.redo().catch(() => {});
  }

  exec(command: EditorCommand, params?: Record<string, unknown>): void {
    if (!this.studio) return;
    if (command === 'find') {
      // 찾기는 대화상자를 여므로 allowDialog.
      void execStudio(this.studio, FIND_COMMAND, params, true);
      return;
    }
    const id = APP_COMMANDS[command];
    if (id) void execStudio(this.studio, id, params);
  }

  // ── 명령 영역·상태 막대·쪽 목록이 쓰는 studio 통로 ──────
  /** 로드된 studio. 로드 전·실패 뒤면 null(호출부는 단추를 숨기거나 값을 비운다). */
  get studioInstance(): StudioInstance | null {
    return this.studio;
  }

  /** studio 명령을 직접 실행한다(명령 표의 studioId·allowDialog 그대로). */
  runCommand(id: string, params?: Record<string, unknown>, allowDialog = false): void {
    if (!this.studio) return;
    void execStudio(this.studio, id, params, allowDialog);
  }

  /** 화면에 보이는 쪽(1부터). 아직 모르면 null. */
  get visiblePage(): number | null {
    return this.visible?.page ?? null;
  }

  /** 보이는 쪽이 바뀌면 부른다(1부터). 끊는 함수를 돌려준다. */
  onVisiblePageChanged(cb: (page: number, pageCount: number) => void): () => void {
    this.pageCbs.add(cb);
    return () => this.pageCbs.delete(cb);
  }

  /** 문서 내용이 바뀌면 부른다(studio onContentChanged, 250ms 스로틀). 끊는 함수를 돌려준다. */
  onContentChanged(cb: () => void): () => void {
    this.contentCbs.add(cb);
    return () => this.contentCbs.delete(cb);
  }

  /** 쪽으로 이동한다(1부터). 옮겼으면 true. */
  async gotoPage(page: number): Promise<boolean> {
    if (!this.studio) return false;
    try {
      return (await this.studio.gotoPage(page - 1)).moved;
    } catch {
      return false;
    }
  }

  /** 바뀐 곳으로 옮기고 그 글을 고른다. 글을 못 찾으면 그 쪽까지만 간다. */
  async showChange(place: Place, side?: Side): Promise<void> {
    const turn = ++this.showTurn;
    // 고르면 편집기가 초점을 가져간다. 누르던 단추로 돌려, 이어 누르거나 친 글이 고른 글을 덮지 않게 한다.
    const focused = document.activeElement;
    if (side && this.studio) {
      try {
        const tools = agentToolsOf(this.studio);
        for (const find of searchTerms(side)) {
          const found = await tools.call('search_text', { query: find, caseSensitive: true });
          if (turn !== this.showTurn) return;
          const occurrence = found.ok ? pickHit(parseHits(found.content), place, side) : null;
          if (occurrence === null) continue;
          const selected = await tools.call('select_text', { find, occurrence });
          this.studio.element.blur();
          if (focused instanceof HTMLElement && focused.isConnected) focused.focus();
          if (selected.ok || turn !== this.showTurn) return;
        }
      } catch {
        // 아래에서 쪽으로 간다.
      }
    }
    if (turn === this.showTurn && place.page !== undefined) await this.gotoPage(place.page);
  }

  /** 서식 변경 구독(format-state-v1). studio가 없으면 빈 해제 함수. */
  onFormatChanged(cb: (state: StudioFormatState) => void): () => void {
    if (!this.studio) return () => {};
    try {
      return this.studio.onFormatChanged((event) => {
        const s = event?.state as StudioFormatState | undefined;
        if (s && typeof s === 'object') cb(s);
      });
    } catch {
      return () => {};
    }
  }

  /** 현재 서식·쪽 수·선택을 한 번에 읽는다. 실패한 자리는 null. */
  async readShellState(): Promise<{
    format: StudioFormatState | null;
    pageCount: number | null;
    page: number | null;
    section: number | null;
    paragraph: number | null;
  }> {
    if (!this.studio) {
      return { format: null, pageCount: null, page: null, section: null, paragraph: null };
    }
    const [format, doc, sel] = await Promise.all([
      (async () => {
        try {
          return await this.studio!.getFormatState();
        } catch {
          return null;
        }
      })(),
      (async () => {
        try {
          return await this.studio!.getDocumentState();
        } catch {
          return null;
        }
      })(),
      (async () => {
        try {
          return await this.studio!.getSelectionContext();
        } catch {
          return null;
        }
      })(),
    ]);
    return {
      format,
      pageCount: doc?.pageCount ?? null,
      page: sel?.page ?? null,
      section: sel?.target ? sel.target.section : null,
      paragraph: sel?.target ? sel.target.paragraph : null,
    };
  }

  /** 초점이 다른 곳(AI 패널 등)에 있으면 studio로 돌린다. 이미 studio면 그대로 둔다. */
  focusStudio(): void {
    const frame = this.studio?.element;
    if (frame && document.activeElement !== frame) frame.focus();
  }

  focus(): void {
    this.container.querySelector('iframe')?.focus();
    this.container.focus();
  }

  destroy(): void {
    this.tornDown = true;
    this.pageCbs.clear();
    this.contentCbs.clear();
    this.interactionCbs.clear();
    try {
      this.studio?.destroy();
    } catch {
      // 이미 닫혀 있어도 탭 닫기는 계속한다.
    }
    this.container.remove();
    this.studio = null;
  }
}
