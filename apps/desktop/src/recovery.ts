// 임시 보관과 되살리기: 열린 탭의 내용을 때맞춰 보관하고(규칙은 draft-schedule.ts), 비정상 종료 뒤에
// 남은 것을 홈과 파일을 열 때 보여 준다. 저장 자리는 Rust(src-tauri/src/drafts.rs).
import { invoke } from '@tauri-apps/api/core';

import { confirmDialog, notice } from './dialog';
import { deleteLegacyRow, importLegacy, readLegacyRows } from './draft-legacy';
import { DraftSchedule, type DraftDoc } from './draft-schedule';
import { t, tx } from './i18n';
import { svg } from './icons';
import { OfficeEditor } from './office-editor';
import { folderOf } from './platform';
import { toBase64 } from './store';
import type { Tab } from './tabs';
import { clockTime } from './time-text';

export interface LeftDraft {
  id: string;
  /** 저장한 적 없으면 빈 글. */
  path: string;
  name: string;
  kind: string;
  savedAt: number;
  state: 'same' | 'changed' | 'gone' | 'unavailable' | 'unsaved';
}

export interface RecoveryHooks {
  tabs(): readonly Tab[];
  /** 원본 파일을 연 것으로 두고 그 내용 자리에 보관한 바이트를 싣는다. */
  openOriginal(path: string, bytes: Uint8Array): Promise<Tab | null>;
  openUnsaved(name: string, kind: string, id: string, bytes: Uint8Array): Promise<Tab | null>;
  removeTab(tab: Tab): void;
  /** 편집기에 직접 물은 바뀜(HWP의 알림은 늦게 온다). */
  isDirty(tab: Tab): Promise<boolean>;
  /** 싣지 못한 탭을 치운다. */
  dropTab(tab: Tab): void;
  /** 목록이 바뀌었다. */
  changed(): void;
}

interface TabDoc extends DraftDoc {
  tab: Tab;
}

/** 멈춘 엔진을 되살릴 때 쓰는 중인 보관본을 기다리는 한도. */
const WRITE_WAIT_MS = 10_000;
/** 응답이 없는 편집기 하나가 다른 탭의 보관까지 막지 않게 한다. */
const TAKE_TIMEOUT_MS = 60_000;

const PROTECTED_NOTE = '암호가 걸린 문서는 임시 보관을 하지 않습니다. 자주 저장해 주세요';
const SLIDES_NOTE = '슬라이드(PPTX)는 임시 보관을 하지 않습니다. 자주 저장해 주세요';

const newId = (): string =>
  Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');

/** LibreOffice는 슬라이드를 내보낼 때 되돌리기 항목을 더할 수 있어, 슬라이드는 보관하지 않는다. */
const isSlides = (tab: Tab): boolean =>
  ['pptx', 'ppt', 'odp'].includes(tab.record.kind) ||
  (tab.editor instanceof OfficeEditor && tab.editor.docType === 'slides');

function within<T>(ms: number, work: Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('timeout')), ms);
    work.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

/** 되살릴 수 없는 까닭. 그런 때는 새 문서로 연다. */
function whyUnsaved(state: LeftDraft['state'] | 'open'): string {
  switch (state) {
    case 'changed':
      return t('원본 파일이 그 뒤에 바뀌어 새 문서로 열었습니다');
    case 'gone':
      return t('원본 파일이 옮겨졌거나 삭제되어 새 문서로 열었습니다');
    case 'unavailable':
      return t('원본 파일의 폴더나 저장 장치를 찾을 수 없어 새 문서로 열었습니다');
    case 'open':
      return t('같은 파일에 저장하지 않은 변경이 있어 새 문서로 열었습니다');
    case 'unsaved':
      return t('저장한 적 없는 문서를 되살렸습니다. 저장해 주세요');
    case 'same':
      return t('저장하지 못한 내용을 되살렸습니다. 저장해 주세요');
  }
}

export class Recovery {
  private items: LeftDraft[] = [];
  private docs = new WeakMap<Tab, TabDoc>();
  private told = new WeakSet<Tab>();
  private toldFull = false;
  private toldSlides = false;
  private restoring = false;
  private readonly hooks: RecoveryHooks;
  private readonly schedule: DraftSchedule<TabDoc>;

  constructor(hooks: RecoveryHooks) {
    this.hooks = hooks;
    this.schedule = new DraftSchedule<TabDoc>({
      now: () => Date.now(),
      newId,
      write: async (id, doc, bytes) => {
        const { record } = doc.tab;
        await invoke('draft_write', { id, docId: record.id, name: record.name, kind: record.kind, b64: toBase64(bytes) });
      },
      remove: (id) => this.remove(id),
      release: async (id) => {
        await invoke('draft_release', { id });
        await this.reload();
      },
      failed: (error) => {
        void invoke('dw_log', { msg: `draft_failed ${String(error)}` }).catch(() => {});
        if (error === 'disk_full' && !this.toldFull) {
          this.toldFull = true;
          notice(t('디스크 공간이 부족해 임시 보관을 하지 못합니다. 공간을 비우고 저장해 주세요'));
        }
      },
    });
  }

  /** 옛 자동 저장을 옮기고 남은 것을 읽는 일. 시작을 막지 않는다. */
  private loaded: Promise<void> = Promise.resolve();

  /** 보관을 시작한다. 남은 것은 뒤에서 읽는다(Rust가 켤 때 있던 것을 이미 정해 두었다). */
  start(): void {
    window.setInterval(() => {
      this.warnSlides();
      void this.schedule.tick(this.open());
    }, 1000);
    this.loaded = this.importOld()
      .catch((e) => void invoke('dw_log', { msg: `draft_legacy_failed ${String(e)}` }))
      .then(() => this.reload());
  }

  /** 슬라이드를 처음 고쳤을 때 앱 실행마다 한 번 알린다. */
  private warnSlides(): void {
    if (this.toldSlides || !this.hooks.tabs().some((tab) => isSlides(tab) && tab.editor.isDirty())) return;
    this.toldSlides = true;
    notice(t(SLIDES_NOTE));
  }

  private async importOld(): Promise<void> {
    const DONE = 'dw.legacyDrafts';
    if (localStorage.getItem(DONE)) return;
    const all = await importLegacy(await readLegacyRows(), (old) =>
      invoke('draft_import', {
        id: old.id,
        name: old.name,
        kind: 'hwp',
        savedAt: old.savedAt,
        legacy: old.row,
        b64: toBase64(old.data),
      }),
    );
    // 실패한 행은 다음 시작에 다시 옮긴다. 이미 옮긴 것은 덮지 않는다.
    if (all) localStorage.setItem(DONE, '1');
  }

  private async reload(): Promise<void> {
    this.items = await invoke<LeftDraft[]>('draft_list').catch(() => []);
    this.hooks.changed();
  }

  private async remove(id: string): Promise<void> {
    const legacy = await invoke<string | null>('draft_remove', { id });
    // 보관본은 지워졌다. 옛 행은 다시 옮기지 않으므로 지우지 못해도 된다.
    if (legacy) await deleteLegacyRow(legacy).catch((e) => void invoke('dw_log', { msg: `draft_legacy_delete ${String(e)}` }));
  }

  // ── 열린 탭 ─────────────────────────────────
  private doc(tab: Tab): TabDoc | null {
    const { editor } = tab;
    if (!editor.draftSeq || !editor.draftBytes || isSlides(tab)) return null;
    let doc = this.docs.get(tab);
    if (!doc) {
      doc = {
        tab,
        isDirty: () => editor.isDirty(),
        seq: () => editor.draftSeq!(),
        busy: () => editor.draftBusy?.() ?? false,
        editing: () => editor.draftEditing?.() ?? false,
        lost: () => editor instanceof OfficeEditor && editor.contentLost,
        take: async () => {
          const bytes = await within(TAKE_TIMEOUT_MS, editor.draftBytes!());
          if (bytes === null && !this.told.has(tab)) {
            this.told.add(tab);
            notice(t(PROTECTED_NOTE));
          }
          return bytes;
        },
      };
      this.docs.set(tab, doc);
    }
    return doc;
  }

  private open(): TabDoc[] {
    return this.hooks.tabs().flatMap((tab) => this.doc(tab) ?? []);
  }

  /** 저장을 감싼다: 돌려준 함수에 성공했는지를 준다. */
  async saving(tab: Tab): Promise<(saved: boolean) => Promise<void>> {
    const doc = this.doc(tab);
    return doc ? this.schedule.saving(doc) : async () => {};
  }

  /** 탭을 닫거나 창을 닫는다(저장했거나 저장 안 함을 골랐다). */
  async close(tab: Tab): Promise<void> {
    const doc = this.doc(tab);
    if (doc) await this.schedule.close(doc);
  }

  /** 탭의 보관본을 지우지 않고 목록에 남긴다. */
  async keep(tab: Tab): Promise<void> {
    const doc = this.doc(tab);
    if (doc) await this.schedule.keep(doc);
  }

  /** 엔진이 멈춘 탭에 다시 실을 내용. 읽지 못하면 던진다. */
  async lastContent(tab: Tab): Promise<{ bytes: Uint8Array; takenAt: number } | null> {
    const doc = this.doc(tab);
    const latest = doc && (await this.schedule.written(doc, WRITE_WAIT_MS));
    if (!latest) return null;
    const bytes = await invoke<ArrayBuffer>('draft_read', { id: latest.id });
    return { bytes: new Uint8Array(bytes), takenAt: latest.takenAt };
  }

  // ── 남은 것 ─────────────────────────────────
  /** 홈에 올리는 목록. 없으면 null. */
  banner(): HTMLElement | null {
    if (this.items.length === 0) return null;
    const make = (tag: string, className: string, text = ''): HTMLElement => {
      const node = document.createElement(tag);
      node.className = className;
      node.textContent = text;
      return node;
    };
    const root = make('section', 'recover');
    root.setAttribute('aria-label', t('저장하지 못한 문서'));
    root.append(
      make('h3', '', t('저장하지 못한 문서')),
      make('p', 'recover-note', t('앱이 저장 전에 끝나 남은 내용입니다. 되살려도 원본 파일은 저장하기 전까지 바뀌지 않습니다.')),
    );
    for (const item of this.items) {
      const row = make('div', 'recover-row');
      const text = make('div', 'recover-text');
      const where = item.path ? folderOf(item.path) ?? '' : t('저장한 적 없음');
      const sub = make('small', '', tx('{time}에 보관', { time: clockTime(item.savedAt) }) + ` · ${where}`);
      sub.title = item.path;
      text.append(make('b', '', item.name), sub);
      const button = (label: string, className: string, icon: string, run: () => Promise<void>): HTMLElement => {
        const node = document.createElement('button');
        node.type = 'button';
        node.className = `dw-btn ${className}`;
        node.innerHTML = svg(icon);
        node.append(make('span', '', label));
        node.addEventListener('click', () => void run());
        return node;
      };
      row.append(
        text,
        button(t('되살리기'), 'primary recover-restore', 'undo', () => this.restore(item.id)),
        button(t('버리기'), 'recover-discard', 'trash', () => this.discard(item)),
      );
      root.append(row);
    }
    return root;
  }

  /** 파일을 연 뒤: 그 파일의 남은 내용이 있으면 묻는다. */
  async offerFor(tab: Tab): Promise<void> {
    await this.loaded;
    // 읽는 사이에 닫았거나 다른 탭으로 갔으면 묻지 않는다(홈 목록에 남아 있다).
    if (!this.hooks.tabs().includes(tab)) return;
    const item = this.items.find((i) => i.path !== '' && i.path === tab.record.path);
    if (!item || document.querySelector('.dialog-backdrop')) return;
    const choice = await confirmDialog({
      title: t('저장하지 못한 내용이 있습니다'),
      message: `${item.name}\n\n${tx('{time}에 보관', { time: clockTime(item.savedAt) })}`,
      buttons: [t('되살리기'), t('버리기'), t('나중에')],
    });
    if (choice === 0) await this.restore(item.id);
    else if (choice === 1) await this.discard(item);
  }

  private async discard(item: LeftDraft): Promise<void> {
    const choice = await confirmDialog({
      title: t('보관한 내용을 버릴까요?'),
      message: `${item.name}\n\n${t('버리면 되살릴 수 없습니다.')}`,
      buttons: [t('버리기'), t('취소')],
    });
    if (choice !== 0) return;
    try {
      await this.remove(item.id);
    } catch {
      notice(t('버리지 못했습니다'));
    }
    await this.reload();
  }

  private async restore(id: string): Promise<void> {
    if (this.restoring) return;
    this.restoring = true;
    try {
      // 목록을 그린 뒤에 파일이 바뀌었을 수 있다.
      await this.reload();
      const item = this.items.find((i) => i.id === id);
      if (!item) return;
      const bytes = new Uint8Array(await invoke<ArrayBuffer>('draft_read', { id }));
      let how: LeftDraft['state'] | 'open' = item.state;
      const open = item.path ? this.hooks.tabs().find((tab) => tab.record.path === item.path) : undefined;
      if (how === 'same' && open && (await this.hooks.isDirty(open))) how = 'open';
      let tab: Tab | null;
      if (how === 'same') {
        if (open) this.hooks.removeTab(open);
        tab = await this.hooks.openOriginal(item.path, bytes);
      } else {
        tab = await this.hooks.openUnsaved(item.name, item.kind, id, bytes);
      }
      if (!tab || tab.editor.loadFailed || !tab.editor.holdDirty) {
        if (tab) this.hooks.dropTab(tab);
        notice(t('되살리지 못했습니다. 보관한 내용은 남겨 두었습니다'));
        return;
      }
      tab.editor.holdDirty();
      await invoke('draft_claim', { id });
      const doc = this.doc(tab);
      if (doc) this.schedule.adopt(doc, id, item.savedAt);
      await this.reload();
      notice(whyUnsaved(how));
    } catch (error) {
      void invoke('dw_log', { msg: `draft_restore_failed ${String(error)}` }).catch(() => {});
      notice(t('되살리지 못했습니다. 보관한 내용은 남겨 두었습니다'));
    } finally {
      this.restoring = false;
    }
  }
}
