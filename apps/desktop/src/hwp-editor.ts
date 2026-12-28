// HWP·HWPX 편집기. 편집은 rhwp studio(웹뷰 안 iframe)가 하고, 앱은 어댑터(src/hwp-sdk.ts)로만
// 이야기한다. SDK가 vendor에 없으면 화면에 알리고 조용히 열기를 마친다(빌드·실행은 계속 된다).
//
// dirty 추적: studio의 onContentChanged(사람 편집 포함, 250ms 스로틀)로 따라 간다 — 폴링 없음.
// 저장·문서 로드의 dirty 해제도 같은 이벤트(reason host-save/document-load)로 온다.
import { svg } from './icons';
import { MIN_PASSWORD, passwordFor, savePlan, type PasswordAsker, type SaveIntent } from './save-protection';
import { invoke } from '@tauri-apps/api/core';
import { onAway } from './away';
import { parseHits, pickHit, searchTerms, type Place, type Side } from './compare-text';
import type { DocEditor, EditorCommand } from './editors';
import {
  agentToolsOf,
  createHwpStudio,
  execStudio,
  loadStudioFile,
  PASSWORD_INPUT_ID,
  resolveHwpctrl,
  type StudioSaveReceipt,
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

/**
 * 암호본을 만드는 동안 studio가 화면을 붙든다(느린 PC에서 수 초). 시간을 잴 수 없어 바로 띄우고,
 * 그려진 뒤에 돌아온다. 돌려받은 것을 불러 치운다.
 */
async function showLocking(): Promise<() => void> {
  const busy = document.createElement('div');
  busy.className = 'past-busy save-busy';
  busy.setAttribute('role', 'status');
  busy.innerHTML = svg('spinner');
  busy.append(t('저장하는 중'));
  document.body.append(busy);
  // 가려진 창에서는 프레임이 오지 않는다.
  await new Promise<void>((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    setTimeout(resolve, 100);
  });
  return () => busy.remove();
}

export class NoLockedCopy extends Error {
  constructor() {
    super('no-locked-copy');
  }
}

export interface Unlock {
  password?: string;
  /** 암호가 맞지 않을 때: 창을 사람에게 남기거나(ask), 열기를 그만둔다(fail). */
  otherwise: 'ask' | 'fail';
  /** 열린 것에 암호가 없어도 보호를 잇는다. */
  keep?: boolean;
}

export class HwpEditor implements DocEditor {
  readonly container: HTMLElement;
  /** 암호로 보호한 문서를 열었다. 암호는 이 탭의 메모리에만 있다. */
  private protectedDoc = false;
  private password: string | null = null;
  private loading = false;
  private unknownProtection = false;
  /** 사람이 '암호 없이 저장'을 골랐다. */
  private unsealed = false;
  /** 내보낸 바이트의 보호. null은 보호를 푼 평문이다. */
  private readonly seals = new WeakMap<
    Uint8Array,
    { password: string; receipt: StudioSaveReceipt } | null
  >();
  /** 열기 전에 준다: 암호를 물으면 이것으로 답한다. */
  unlock: Unlock | null = null;
  /** 맞는 암호가 없어 열지 못했다. */
  locked = false;
  /** 저장 암호를 묻는 곳. 앱이 준다. */
  askPassword: PasswordAsker | null = null;
  private studio: StudioInstance | null = null;
  private showTurn = 0;
  private dirty = false;
  /** 아직 저장하지 않았는데 studio는 깨끗하다고 여김(restore로 다시 실음, 저장 알림 중에 고침). 따로 든다. */
  private restored = false;
  private dirtyCb: (() => void) | null = null;
  /** 내용이 바뀐 알림의 수(임시 보관본의 편집 번호). */
  private edits = 0;
  private composing = false;
  private offAway: (() => void) | null = null;
  private pressing = false;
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
    this.loading = true;
    try {
      await this.loadInto(bytes, name);
    } finally {
      this.loading = false;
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
    // 네이티브 메뉴 가속기와 같은 수명주기 단축키 — studio가 가로채 여기로 넘긴다. 여는 동안(암호 창
    // 포함)에는 까닭을 알리는 인쇄만 넘긴다: 다 열리지 않은 문서를 저장하지 않게.
    this.studio.onHostShortcut((event) => {
      if (this.loading && event.commandId !== 'file:print') return;
      this.hostShortcutCb?.(event.commandId);
    });
    const opening = this.watchOpenPassword();
    const answering = this.unlock ? this.answerPassword(this.unlock) : () => {};
    try {
      await loadStudioFile(this.studio, bytes, name);
    } catch (error) {
      const text = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
      void invoke('dw_log', { msg: `hwp_load_failed ${text}` }).catch(() => {});
      answering();
      opening.stop();
      this.showUnavailable();
      return;
    }
    const tLoad = performance.now();
    this.protectedDoc = await this.studio
      .getSaveProtectionState()
      .then(
        (state) => state.requiresPasswordForSave,
        () => {
          // 저장은 상태를 다시 읽고, 못 읽으면 쓰지 않는다.
          this.unknownProtection = true;
          return false;
        },
      );
    if (this.protectedDoc && opening.value().length >= MIN_PASSWORD) this.password = opening.value();
    answering();
    opening.stop();
    // 보호하던 탭에 암호 없는 지난 버전을 되돌렸다: 보호를 잇고, 저장하면 다시 건다.
    if (!this.protectedDoc && this.unlock?.keep) {
      // 암호를 모르면 다음 저장 때 묻는다.
      this.protectedDoc = true;
      this.resealed = true;
      this.password = this.unlock.password ?? null;
      this.restored = true;
      this.dirty = true;
    }
    void invoke('dw_log', {
      msg: `hwp_load studio_ms=${Math.round(tStudio - t0)} load_ms=${Math.round(tLoad - tStudio)} bytes=${bytes.length}`,
    }).catch(() => {});
    if (this.tornDown) return;
    // 사람 편집·에이전트 편집·저장/로드 초기화 전부 여기로 온다(250ms 스로틀).
    this.studio.onContentChanged((event) => {
      this.edits += 1;
      if (event.dirty) this.markDirty();
      else if (!this.restored) this.clearDirty();
      for (const cb of this.contentCbs) cb();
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
    doc.addEventListener('compositionstart', () => (this.composing = true), true);
    doc.addEventListener('compositionend', () => (this.composing = false), true);
    doc.addEventListener('pointerdown', () => (this.pressing = true), true);
    const away = (): void => {
      this.composing = false;
      this.pressing = false;
    };
    // iframe 밖에서 뗀 손과 초점을 잃으며 끊긴 조합.
    this.studio?.element?.contentWindow?.addEventListener('blur', away);
    this.offAway = onAway(away);
    for (const name of ['pointerup', 'pointercancel'] as const) {
      doc.addEventListener(name, () => (this.pressing = false), true);
    }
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
    // 끝나지 않은 요청까지 함께 치운다.
    this.studio?.destroy();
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
    await loadStudioFile(this.studio, bytes, name);
    this.edits += 1;
    this.markDirty();
  }

  holdDirty(): void {
    this.restored = true;
    this.markDirty();
  }

  /** 아직 여는 중이다(암호를 기다리는 때도). */
  get opening(): boolean {
    return this.loading;
  }

  get loadFailed(): boolean {
    return this.studio === null;
  }

  draftSeq(): string {
    return String(this.edits);
  }

  draftBusy(): boolean {
    return !this.studio || this.composing || this.pressing;
  }

  /** 저장에 암호가 필요한 문서는 평문으로 남기지 않는다. 알 수 없으면 던져서 뜨지 않는다. */
  async draftBytes(): Promise<Uint8Array | null> {
    if (!this.studio) throw new Error('studio-missing');
    const { requiresPasswordForSave } = await this.studio.getSaveProtectionState();
    if (this.sealed || requiresPasswordForSave) return null;
    const revision = await this.revision();
    const bytes = await this.plainBytes();
    this.exportedAt.set(bytes, revision);
    return bytes;
  }

  /** 파일 이름의 확장자로 저장 형식을 정한다. */
  setFormatFor(name: string): void {
    this.exportFormat = name.toLowerCase().endsWith('.hwpx') ? 'hwpx' : 'hwp';
  }

  /** name을 주면 그 확장자의 형식으로 내보낸다(다른 이름으로 저장). */
  async exportBytes(name?: string, intent: SaveIntent = { interactive: true }): Promise<Uint8Array> {
    const format = name === undefined ? this.exportFormat : name.toLowerCase().endsWith('.hwpx') ? 'hwpx' : 'hwp';
    const studio = this.studio;
    if (!studio) throw new Error('hwpctrl-export-missing');
    // 보호 상태를 못 읽으면 던진다(평문으로 물러서지 않는다).
    const { requiresPasswordForSave } = await studio.getSaveProtectionState();
    const protectedDoc = !this.unsealed && (this.protectedDoc || requiresPasswordForSave);
    const password = await passwordFor(savePlan(protectedDoc, this.password, intent), this.askPassword);
    if (password === null) {
      const revision = await this.revision();
      const bytes = await this.plainBytes(format);
      this.exportedAt.set(bytes, revision);
      // 보호하던 문서를 사람이 풀었다. 쓰기가 끝나면 그때부터 보호하지 않는다.
      if (protectedDoc) this.seals.set(bytes, null);
      return bytes;
    }
    // 암호를 묻는 동안 달라졌을 수 있어 지금 다시 읽는다.
    const state = await studio.getSaveProtectionState();
    const revision = await this.revision();
    const done = await showLocking();
    const sealed = await studio
      .exportPasswordProtectedDocument({
        schemaVersion: 1,
        format,
        password,
        expectedDocumentEpoch: state.documentEpoch,
        expectedChangeSeq: state.changeSeq,
      })
      .finally(done);
    // 확인에는 이 필드만 받는다(더 실으면 거절된다).
    const { bytes, exportId, documentEpoch, changeSeq, protection } = sealed;
    const receipt = { exportId, documentEpoch, changeSeq, format: sealed.format, protection };
    this.exportedAt.set(bytes, revision);
    this.seals.set(bytes, { password, receipt });
    return bytes;
  }

  /**
   * 지난 버전으로 남길 지금 내용. 암호 문서는 잠근 것만 만든다. 암호를 모르면 던진다(묻지 않는다:
   * '암호 없이'를 고를 자리가 아니다).
   */
  async copyBytes(): Promise<Uint8Array> {
    if (this.sealed && (this.password === null || this.password.length < MIN_PASSWORD)) throw new NoLockedCopy();
    return this.exportBytes(undefined, { interactive: false });
  }

  async plainBytes(format = this.exportFormat): Promise<Uint8Array> {
    const ctrl = this.studio ? resolveHwpctrl(this.studio) : null;
    if (!ctrl) throw new Error('hwpctrl-export-missing');
    return ctrl.exportBytes(format);
  }

  /** 내용에서 나온 것(첫 쪽 그림·보관본)을 남기면 안 된다. 보호 상태를 못 읽었어도 그렇다. */
  get sealed(): boolean {
    return this.unknownProtection || (this.protectedDoc && !this.unsealed);
  }

  /** 보호하던 탭에 암호 없는 내용을 실었다. 저장할 때까지 파일은 평문이다. */
  resealed = false;

  /** 다음 저장부터 이 암호로 잠근다. 저장할 때까지는 바뀐 문서다. */
  protect(password: string): void {
    this.protectedDoc = true;
    this.unsealed = false;
    this.password = password;
    this.holdDirty();
  }

  /** 파일로 쓸 때 암호가 걸려야 하는 문서인가(exportBytes와 같은 판정). */
  async needsPassword(): Promise<boolean> {
    if (this.sealed) return true;
    if (this.unsealed || !this.studio) return false;
    return (await this.studio.getSaveProtectionState()).requiresPasswordForSave;
  }

  /** 지금 문서의 암호(메모리에만 있다). */
  get documentPassword(): string | undefined {
    return this.password ?? undefined;
  }

  /**
   * studio의 암호 창에 `unlock`의 암호를 한 번 넣는다. 맞지 않거나 없으면 사람에게 남기거나
   * 창을 닫는다. 화면 밖 편집기의 창은 아무도 못 보므로 닫지 않으면 열기가 끝나지 않는다.
   */
  private answerPassword(unlock: Unlock): () => void {
    const doc = this.studio?.element?.contentDocument;
    if (!doc) return () => {};
    let tried = false;
    let answered: Element | null = null;
    const answer = (): void => {
      const input = doc.getElementById(PASSWORD_INPUT_ID) as HTMLInputElement | null;
      if (!input || input === answered) return;
      answered = input;
      if (!tried && unlock.password) {
        tried = true;
        input.value = unlock.password;
        input.dispatchEvent(
          new (doc.defaultView ?? window).KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }),
        );
      } else if (unlock.otherwise === 'fail') {
        this.locked = true;
        input.closest('[role="dialog"]')?.querySelector<HTMLElement>('.dialog-close')?.click();
      }
    };
    // 창은 모양을 다 갖춘 뒤 keydown을 듣기 시작하므로 다음 차례에 답한다.
    const observer = new MutationObserver(() => setTimeout(answer, 0));
    observer.observe(doc.body, { childList: true, subtree: true });
    return () => observer.disconnect();
  }

  /**
   * studio의 암호 창에 친 것을 읽는다(같은 출처의 iframe). 여는 데 성공한 암호만 남긴다.
   * 창의 모양이 달라져 못 읽으면 저장할 때 묻는다.
   */
  private watchOpenPassword(): { value(): string; stop(): void } {
    const doc = this.studio?.element?.contentDocument;
    let typed = '';
    const read = (): void => {
      const input = doc?.getElementById(PASSWORD_INPUT_ID) as HTMLInputElement | null;
      if (input?.value) typed = input.value;
    };
    const events = ['input', 'keydown', 'click'] as const;
    for (const name of events) doc?.addEventListener(name, read, true);
    return {
      value: () => typed,
      stop: () => {
        typed = '';
        for (const name of events) doc?.removeEventListener(name, read, true);
      },
    };
  }

  isDirty(): boolean {
    return this.dirty;
  }

  /** 250ms 늦게 오는 알림을 기다리지 않고 studio에 직접 묻는다(닫기 판정). */
  async isDirtyNow(): Promise<boolean> {
    // 여는 동안(암호 창 포함)에는 studio에 문서가 없어 물으면 실패한다.
    if (!this.studio || this.loading || this.restored) return this.dirty;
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
    // 파일에 쓰였으니 그 바이트의 보호가 지금 파일의 보호다.
    const seal = this.seals.get(saved);
    if (seal !== undefined) {
      this.unsealed = seal === null;
      this.protectedDoc = seal !== null;
      this.password = seal?.password ?? null;
    }
    const settled = settleSaved({
      exported: this.exportedAt.get(saved) ?? null,
      revision: () => this.revision(),
      // studio의 dirty 해제·draft 정리 통지. capability가 없어 실패해도 앱 dirty는 정리한다.
      notify: () =>
        (seal ? studio.acknowledgeHostSave({ schemaVersion: 1, ...seal.receipt }) : studio.notifySaved()).then(
          () => {},
          (e: unknown) => {
            void invoke('dw_log', { msg: `hwp_saved_notice_failed ${(e as { code?: string })?.code ?? ''}` }).catch(() => {});
          },
        ),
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
    this.offAway?.();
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
