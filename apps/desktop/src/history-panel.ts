// 지난 버전: 문서 옆 목록(AI 패널과 같은 자리), 지난 버전 보기, 되돌리기, 이름 붙이기, 지우기.
// 보관과 쓰기는 모두 저장소(src-tauri/src/store/history.rs)가 한다. 시안은 .dev/시안/versions/.
import { kindLabel, placeLabel, split, type Change, type Place, type Report, type Side } from './compare-text';
import { confirmDialog, notice } from './dialog';
import { currentLang, t, tx } from './i18n';
import { svg } from './icons';
import { LOCKED, openPastPages, type PastPages } from './past-pages';
import { folderOf } from './platform';
import {
  historyCompare,
  historyDelete,
  historyList,
  historyName,
  historyNameCurrent,
  historyRead,
  historyRestore,
  historySave,
  pickSavePath,
  type HistoryEntry,
} from './store';
import type { Tab } from './tabs';

export interface HistoryHost {
  tab(): Tab | null;
  /** 저장하지 않은 내용이 있으면 그 바이트, 없으면 undefined(파일 내용이 지금 문서다). */
  unsaved(tab: Tab): Promise<Uint8Array | undefined>;
  /** 파일을 다시 읽어 같은 자리의 탭에 연다. */
  reload(tab: Tab): Promise<void>;
  /** 밖에서 바뀐 파일 때문에 거절됐으면 묻고 true. */
  outside(tab: Tab, code: string): boolean;
  /** 패널이 열리면 AI 패널을 감춘다. */
  hideAi(): void;
  opened(open: boolean): void;
  /** 편집기가 할 수 있는 만큼 그 자리를 보여 준다(쪽·시트·칸·슬라이드). */
  /** 그 자리로 옮긴다. `side`가 있으면 그 글을 골라 눈에 띄게 한다. */
  goTo(tab: Tab, place: Place, side?: Side): void;
  /** 암호 문서면 지금 문서를 연 암호. */
  password(tab: Tab): string | undefined;
}

const COMPARABLE = ['hwp', 'hwpx', 'docx', 'xlsx', 'pptx'];
/** 그 버전을 지금 문서와 견줄 수 있는지. HWP와 HWPX는 서로 된다. */
function comparable(tab: Tab, entry: HistoryEntry): boolean {
  return COMPARABLE.includes(tab.record.kind) && (entry.sameFormat || tab.record.kind.startsWith('hwp'));
}

const KINDS: Record<HistoryEntry['kind'], { icon: string; label: () => string }> = {
  original: { icon: 'h-inbox', label: () => t('받은 원본') },
  open: { icon: 'doc', label: () => t('열었을 때') },
  save: { icon: 'h-save', label: () => t('저장함') },
  ai: { icon: 'ai', label: () => t('AI가 고침') },
  restore: { icon: 'h-back', label: () => t('되돌림') },
  before_restore: { icon: 'clock', label: () => t('되돌리기 전') },
  kept: { icon: 'clock', label: () => t('다시 열기 전') },
  named: { icon: 'tag', label: () => t('이름 붙임') },
};

const locale = (): string => (currentLang() === 'ko' ? 'ko-KR' : 'en-US');
const format = (at: number, options: Intl.DateTimeFormatOptions): string => new Date(at).toLocaleString(locale(), options);
const timeOf = (at: number): string => format(at, { hour: 'numeric', minute: '2-digit' });
const whenOf = (at: number): string => format(at, { month: 'long', day: 'numeric', hour: 'numeric', minute: '2-digit' });

function dayOf(at: number): string {
  const day = new Date(at).toDateString();
  const now = new Date();
  const date = format(at, { month: 'long', day: 'numeric' });
  if (day === now.toDateString()) return `${t('오늘')}, ${date}`;
  now.setDate(now.getDate() - 1);
  if (day === now.toDateString()) return `${t('어제')}, ${date}`;
  const year = new Date(at).getFullYear() === new Date().getFullYear() ? {} : ({ year: 'numeric' } as const);
  return format(at, { ...year, month: 'long', day: 'numeric', weekday: 'long' });
}

export const sizeText = (bytes: number): string =>
  bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text = ''): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text) node.textContent = text;
  return node;
}

export function button(icon: string, label: string, run: () => void, cls = 'dw-btn'): HTMLButtonElement {
  const b = el('button', cls);
  b.type = 'button';
  if (icon) b.innerHTML = svg(icon);
  b.append(el('span', '', label));
  b.addEventListener('click', run);
  return b;
}

/** 0.5초 넘게 걸리면 `host`에 진행 표시를 띄운다. */
export async function withProgress<T>(host: HTMLElement, label: string, work: Promise<T>): Promise<T> {
  const busy = el('div', 'past-busy');
  busy.setAttribute('role', 'status');
  busy.innerHTML = svg('spinner');
  busy.append(el('span', '', label));
  const timer = window.setTimeout(() => host.append(busy), 500);
  try {
    return await work;
  } finally {
    window.clearTimeout(timer);
    busy.remove();
  }
}

/** 이름을 묻는다. 취소면 null. */
function nameDialog(subtitle: string, initial: string): Promise<string | null> {
  return new Promise((resolve) => {
    const backdrop = el('div', 'dialog-backdrop');
    const box = el('div', 'dialog');
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    const label = el('label', 'history-label', t('이름'));
    const input = el('input', 'history-input');
    input.id = 'history-name';
    input.maxLength = 100;
    input.value = initial;
    label.htmlFor = input.id;
    const finish = (value: string | null): void => {
      backdrop.remove();
      document.removeEventListener('keydown', onKey, true);
      resolve(value);
    };
    const submit = (): void => {
      // 이미 붙인 이름을 지우면 이름을 뗀다.
      if (input.value.trim() || initial) finish(input.value.trim());
      else input.focus();
    };
    const onKey = (e: KeyboardEvent): void => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === 'Escape') finish(null);
      else if (e.key === 'Enter' && e.target === input) submit();
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    const row = el('div', 'dialog-buttons');
    row.append(button('', t('취소'), () => finish(null)), button('tag', t('이름 붙이기'), submit, 'dw-btn primary'));
    box.append(
      el('div', 'dialog-title', t('이 버전에 이름 붙이기')),
      el('div', 'dialog-message', subtitle),
      label,
      input,
      el('div', 'dialog-message', t('이름을 붙인 버전은 자동으로 지우지 않습니다.')),
      row,
    );
    backdrop.append(box);
    document.body.append(backdrop);
    document.addEventListener('keydown', onKey, true);
    input.focus();
    input.select();
  });
}

export class HistoryPanel {
  private entries: HistoryEntry[] = [];
  private selected = '';
  private picked: Set<string> | null = null;
  private restored: { at: number; before: string } | null = null;
  private viewing: { entry: HistoryEntry; pages: PastPages | null; node: HTMLElement; covered: Element[] } | null = null;
  private shownTab: Tab | null = null;
  private comparing: { entry: HistoryEntry; report: Report | null; at: number } | null = null;
  private turn = 0;
  private busy = false;
  private readonly head = el('div', 'history-head');
  private readonly body = el('div', 'history-body');
  private readonly foot = el('div', 'history-foot');
  private readonly bar = document.getElementById('history-bar') as HTMLElement;
  private readonly app = document.getElementById('app') as HTMLElement;

  constructor(
    private readonly element: HTMLElement,
    private readonly host: HistoryHost,
  ) {
    element.setAttribute('aria-label', t('지난 버전'));
    element.append(this.head, this.body, this.foot);
    element.addEventListener('keydown', (e) => this.moveRow(e));
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || document.querySelector('.dialog-backdrop')) return;
      if (this.viewing) this.leaveView();
      else if (this.comparing) this.endCompare();
      else if (this.picked) this.stopPicking();
    });
  }

  get isOpen(): boolean {
    return !this.element.hidden;
  }

  /** 지난 버전을 보는 중이라 문서를 고치는 명령을 받지 않는다. */
  get isViewing(): boolean {
    return this.viewing !== null;
  }

  toggle(): void {
    if (this.isOpen) this.close();
    else this.open();
  }

  open(): void {
    if (!this.host.tab()) return;
    this.host.hideAi();
    this.element.hidden = false;
    this.host.opened(true);
    this.shownTab = null;
    this.tabChanged();
    this.head.querySelector('button')?.focus();
  }

  close(): void {
    if (!this.isOpen) return;
    this.leaveView();
    this.endCompare();
    this.picked = null;
    this.element.hidden = true;
    this.host.opened(false);
  }

  tabChanged(): void {
    // 되돌리는 동안에는 탭을 닫았다가 다시 연다. 그사이 홈이 앞에 와도 패널을 닫지 않는다.
    if (!this.isOpen || this.busy) return;
    const tab = this.host.tab();
    if (!tab) return this.close();
    if (tab === this.shownTab) return;
    this.shownTab = tab;
    this.leaveView();
    this.endCompare();
    this.selected = '';
    this.picked = null;
    this.restored = null;
    void this.refresh();
  }

  /** 저장한 뒤 목록을 다시 읽는다. */
  async refresh(): Promise<void> {
    const tab = this.host.tab();
    if (!this.isOpen || !tab) return;
    const turn = ++this.turn;
    const entries = tab.record.path ? await historyList(tab.record.id).catch(() => null) : [];
    if (turn !== this.turn) return;
    if (entries === null) notice(t('지난 버전을 읽지 못했습니다'));
    this.entries = entries ?? [];
    this.render();
  }

  // ── 목록 ────────────────────────────────────────
  private render(): void {
    if (this.comparing) return this.renderCompare(this.comparing);
    if (this.picked) return this.renderPicking(this.picked);
    this.head.innerHTML = svg('clock');
    this.head.append(el('span', 'history-title', t('지난 버전')), button('close', t('닫기'), () => this.close()));
    const tab = this.host.tab();
    this.body.replaceChildren();
    this.foot.hidden = this.entries.length === 0;
    if (this.restored) this.body.append(this.restoredBox(this.restored));
    else if (tab?.record.path) this.body.append(button('tag', t('지금 문서에 이름 붙이기'), () => void this.nameCurrent()));
    if (this.entries.length === 0) {
      const empty = el('div', 'history-empty');
      empty.innerHTML = svg('clock');
      empty.append(
        el('b', '', t('아직 지난 버전이 없습니다')),
        el('span', '', t('문서를 저장할 때마다 그때의 문서가 여기에 남습니다. 나중에 열어 보고 되돌릴 수 있습니다.')),
      );
      this.body.replaceChildren(empty);
      return;
    }
    this.rows((entry) => this.row(entry));
    const total = this.entries.reduce((sum, e) => sum + e.size, 0);
    this.foot.replaceChildren(
      el('span', '', tx('버전 {n}개, {size}', { n: this.entries.length, size: sizeText(total) })),
      button('trash', t('골라서 지우기'), () => {
        this.leaveView();
        this.picked = new Set();
        this.render();
      }),
    );
  }

  private rows(make: (entry: HistoryEntry) => HTMLElement): void {
    let day = '';
    for (const entry of this.entries) {
      const next = dayOf(entry.at);
      if (next !== day) this.body.append(el('div', 'history-day', (day = next)));
      this.body.append(make(entry));
    }
  }

  private summary(entry: HistoryEntry): HTMLElement {
    const box = el('span', 'history-summary');
    if (entry.name) {
      const name = el('span', 'history-name');
      name.innerHTML = svg('tag');
      name.append(el('span', '', entry.name));
      box.append(name);
    }
    const line = el('span', 'history-line');
    const kind = el('span', 'history-kind');
    kind.innerHTML = svg(KINDS[entry.kind].icon);
    kind.append(el('span', '', KINDS[entry.kind].label()));
    line.append(el('b', '', timeOf(entry.at)), kind);
    box.append(line);
    return box;
  }

  private row(entry: HistoryEntry): HTMLElement {
    const on = entry.id === this.selected;
    const row = el('div', on ? 'history-row on' : 'history-row');
    const main = el('button', 'history-main');
    main.type = 'button';
    main.dataset.entry = entry.id;
    main.setAttribute('aria-expanded', String(on));
    main.append(this.summary(entry));
    main.addEventListener('click', () => {
      this.selected = entry.id;
      // 보는 중에 다른 줄을 누르면 그 버전을 바로 보여 준다.
      if (this.viewing) void this.view(entry);
      else this.render();
      this.focusRow(entry.id);
    });
    row.append(main);
    if (on && !this.viewing) {
      const acts = el('div', 'history-acts');
      const tab = this.host.tab();
      acts.append(button('eye', t('열어 보기'), () => void this.view(entry), 'dw-btn primary'));
      if (tab && comparable(tab, entry)) acts.append(button('compare', t('비교'), () => void this.compare(entry)));
      acts.append(button('tag', t('이름 붙이기'), () => void this.name(entry)));
      row.append(acts);
    }
    return row;
  }

  private focusRow(id: string): void {
    this.body.querySelector<HTMLElement>(`.history-main[data-entry="${CSS.escape(id)}"]`)?.focus();
  }

  private moveRow(e: KeyboardEvent): void {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const rows = [...this.body.querySelectorAll<HTMLElement>('.history-main, .history-pick input')];
    const at = rows.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return;
    e.preventDefault();
    rows[at + (e.key === 'ArrowDown' ? 1 : -1)]?.focus();
  }

  private restoredBox({ at, before }: { at: number; before: string }): HTMLElement {
    const box = el('div', 'history-done');
    box.setAttribute('role', 'status');
    box.append(
      el('b', '', tx('{when}의 문서로 되돌렸습니다', { when: whenOf(at) })),
      el('span', '', t("조금 전 문서는 아래 '되돌리기 전'에 있습니다.")),
      button('h-back', t('되돌리기 취소'), () => {
        const entry = this.entries.find((e) => e.id === before);
        if (entry) void this.goBack(entry, true);
      }),
    );
    return box;
  }

  // ── 이름 ────────────────────────────────────────
  private async name(entry: HistoryEntry): Promise<void> {
    const tab = this.host.tab();
    if (!tab) return;
    const name = await nameDialog(`${whenOf(entry.at)}, ${KINDS[entry.kind].label()}`, entry.name ?? '');
    if (name === null) return;
    await this.act(t('이름을 붙이지 못했습니다'), () => historyName(tab.record.id, entry.id, name));
  }

  private async nameCurrent(): Promise<void> {
    const tab = this.host.tab();
    if (!tab) return;
    const name = await nameDialog(t('지금 문서'), '');
    if (!name) return;
    await this.act(t('이름을 붙이지 못했습니다'), async () =>
      historyNameCurrent(tab.record.id, name, await this.host.unsaved(tab)),
    );
  }

  private async act(failed: string, run: () => Promise<unknown>): Promise<void> {
    try {
      await run();
    } catch (e) {
      console.error('DW history failed', e);
      notice(failed);
    }
    await this.refresh();
  }

  // ── 지난 버전 보기 ──────────────────────────────
  private async view(entry: HistoryEntry): Promise<void> {
    const tab = this.host.tab();
    if (!tab) return;
    this.leaveView();
    this.endCompare();
    const node = el('div', 'past-view');
    node.tabIndex = 0;
    node.setAttribute('aria-label', tx('{when}의 문서', { when: whenOf(entry.at) }));
    // 가려진 지금 문서는 초점도 키 입력도 받지 않는다(PDF의 Delete·화살표처럼 바로 고치는 키가 있다).
    const host = document.getElementById('host') as HTMLElement;
    const covered = [...host.children].filter((child) => !child.hasAttribute('inert'));
    for (const child of covered) child.setAttribute('inert', '');
    const viewing: NonNullable<HistoryPanel['viewing']> = { entry, pages: null, node, covered };
    this.viewing = viewing;
    this.selected = entry.id;
    this.showBar(this.viewBar(entry));
    this.app.classList.add('viewing-past');
    host.append(node);
    this.render();
    this.bar.querySelector<HTMLElement>('.dw-btn.primary')?.focus();
    try {
      await withProgress(
        node,
        t('지난 버전을 여는 중'),
        (async () => {
          const bytes = new Uint8Array(await historyRead(tab.record.id, entry.id));
          // 저장할 때의 형식은 버전 파일의 확장자를 따른다.
          const kind = entry.sameFormat ? tab.record.kind : entry.id.slice(entry.id.lastIndexOf('.') + 1);
          const name = entry.sameFormat ? tab.record.name : `past.${kind}`;
          const pages = await openPastPages(kind, bytes, name, this.host.password(tab));
          if (this.viewing !== viewing) return pages.close();
          viewing.pages = pages;
          await this.fill(viewing);
        })(),
      );
    } catch (e) {
      console.error('DW past view failed', e);
      if (this.viewing !== viewing) return;
      const why =
        e instanceof Error && e.message === LOCKED
          ? t('암호가 지금 문서와 달라 화면에 그릴 수 없습니다. 사본으로 저장해 열어 주세요.')
          : t('이 버전을 화면에 그리지 못했습니다. 사본으로 저장할 수는 있습니다.');
      node.replaceChildren(el('div', 'past-failed', why));
    }
  }

  /** 첫 쪽을 그리고, 나머지는 화면에 가까워질 때 그린다. */
  private async fill(viewing: NonNullable<HistoryPanel['viewing']>): Promise<void> {
    const pages = viewing.pages!;
    const slots = Array.from({ length: pages.count }, () => el('div', 'past-slot'));
    viewing.node.append(...slots);
    const draw = async (i: number): Promise<void> => {
      if (this.viewing !== viewing || slots[i].dataset.drawn) return;
      slots[i].dataset.drawn = '1';
      const sheet = await pages.page(i);
      slots[i].replaceChildren(sheet);
      slots[i].classList.add('drawn');
    };
    await draw(0);
    const near = new IntersectionObserver(
      (seen) => {
        for (const s of seen) if (s.isIntersecting) void draw(slots.indexOf(s.target as HTMLDivElement)).catch(() => {});
      },
      { root: viewing.node, rootMargin: '800px' },
    );
    for (const slot of slots) near.observe(slot);
  }

  private viewBar(entry: HistoryEntry): HTMLElement[] {
    const message = el('div', 'history-msg');
    message.append(
      el('b', '', tx('{when}의 문서입니다', { when: whenOf(entry.at) })),
      el(
        'span',
        '',
        entry.sameFormat
          ? t('보기만 할 수 있습니다. 지금 문서는 그대로 있습니다.')
          : t('지금 파일과 형식이 달라 되돌릴 수는 없습니다. 사본으로 저장해 주세요.'),
      ),
    );
    const icon = el('span', 'history-ico');
    icon.innerHTML = svg('eye');
    return [
      icon,
      message,
      button('h-copy', t('사본으로 저장'), () => void this.saveCopy(entry)),
      ...(entry.sameFormat ? [button('h-back', t('이때로 되돌리기'), () => void this.goBack(entry, false))] : []),
      button('', t('지금 문서로 돌아가기'), () => this.leaveView(), 'dw-btn primary'),
    ];
  }

  private showBar(children: HTMLElement[]): void {
    this.bar.replaceChildren(...children);
    this.bar.hidden = false;
    this.app.classList.add('with-bar');
  }

  private hideBar(): void {
    this.bar.hidden = true;
    this.bar.classList.remove('comparing');
    this.app.classList.remove('with-bar');
  }

  private leaveView(): void {
    const viewing = this.viewing;
    if (!viewing) return;
    this.viewing = null;
    viewing.pages?.close();
    viewing.node.remove();
    for (const child of viewing.covered) child.removeAttribute('inert');
    this.hideBar();
    this.app.classList.remove('viewing-past');
    if (this.isOpen) this.render();
  }

  private async saveCopy(entry: HistoryEntry): Promise<void> {
    const tab = this.host.tab();
    if (!tab) return;
    const name = tab.record.name;
    const dot = name.lastIndexOf('.');
    const ext = entry.sameFormat ? name.slice(dot) : entry.id.slice(entry.id.lastIndexOf('.'));
    const stamp = format(entry.at, { month: 'long', day: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false }).replace(/:/g, '.');
    const target = await pickSavePath(`${dot > 0 ? name.slice(0, dot) : name} (${stamp})${ext}`, folderOf(tab.record.path));
    if (!target) return;
    try {
      await historySave(tab.record.id, entry.id, target);
      notice(t('사본을 저장했습니다'));
    } catch (e) {
      notice(String(e) === 'same_file' ? t('지금 파일에는 사본을 저장할 수 없습니다. 다른 이름을 골라 주세요') : t('저장하지 못했습니다'));
    }
  }

  // ── 비교 ────────────────────────────────────────
  private async compare(entry: HistoryEntry): Promise<void> {
    const tab = this.host.tab();
    if (!tab) return;
    this.leaveView();
    const comparing: NonNullable<HistoryPanel['comparing']> = { entry, report: null, at: 0 };
    this.comparing = comparing;
    this.render();
    try {
      const report = await withProgress(
        this.body,
        t('바뀐 곳을 찾는 중'),
        (async () => historyCompare(tab.record.id, entry.id, await this.host.unsaved(tab), this.host.password(tab)))(),
      );
      if (this.comparing !== comparing) return;
      comparing.report = report;
      this.render();
      this.showChange(0);
    } catch (e) {
      if (this.comparing !== comparing) return;
      console.error('DW compare failed', e);
      const code = (e as { code?: string }).code;
      notice(
        code === 'encrypted'
          ? t('암호가 걸린 문서는 비교할 수 없습니다')
          : code === 'tooLarge'
            ? t('문서가 너무 커서 비교할 수 없습니다')
            : code === 'broken' || code === 'wrongKind'
              ? t('파일이 손상되었거나 형식이 달라 비교할 수 없습니다')
              : t('두 문서를 비교하지 못했습니다. 열어 보기로 확인해 주세요'),
      );
      this.endCompare();
    }
  }

  private endCompare(): void {
    if (!this.comparing) return;
    this.comparing = null;
    this.hideBar();
    if (this.isOpen) this.render();
  }

  private renderCompare(comparing: NonNullable<HistoryPanel['comparing']>): void {
    const { report, entry } = comparing;
    const total = report ? report.changes.length : 0;
    this.head.innerHTML = svg('compare');
    this.head.append(
      el('span', 'history-title', report && total ? tx('바뀐 곳 {n}곳', { n: total }) : t('바뀐 곳')),
      button('clock', t('목록으로'), () => this.endCompare()),
    );
    this.foot.hidden = true;
    this.body.replaceChildren();
    this.compareBar(comparing);
    if (!report) return;
    if (total === 0) {
      const empty = el('div', 'history-empty');
      empty.innerHTML = svg('compare');
      empty.append(el('b', '', report.identical ? t('지금 문서와 같습니다') : t('글은 같습니다')));
      if (!report.identical) {
        empty.append(
          el('span', '', t('모양·그림·차트처럼 글이 아닌 것이 달라졌거나, 다른 프로그램에서 다시 저장한 파일일 수 있습니다. 열어 보면 눈으로 확인할 수 있습니다.')),
          button('eye', t('그때 문서 열어 보기'), () => void this.view(entry)),
        );
      }
      this.body.append(empty);
      return;
    }
    if (report.truncated) this.body.append(el('div', 'history-note', t('바뀐 곳이 많아 앞부분만 보여 줍니다.')));
    report.changes.forEach((change, i) => this.body.append(this.card(change, i)));
  }

  private card(change: Change, i: number): HTMLElement {
    const card = el('button', 'history-card');
    card.type = 'button';
    const place = el('span', 'history-place');
    place.append(el('b', '', placeLabel(change.place)), el('span', 'history-kind', kindLabel(change.kind)));
    const side = (value: Side | undefined, mark: 'del' | 'ins'): HTMLElement => {
      const line = el('span', 'history-text');
      if (!value) line.textContent = t('없었음');
      else {
        for (const part of split(value)) line.append(part.marked ? el(mark, '', part.text) : part.text);
      }
      return line;
    };
    const after = change.new ? side(change.new, 'ins') : el('span', 'history-text', t('지워짐'));
    const grid = el('span', 'history-ba');
    grid.append(el('span', '', t('그때')), side(change.old, 'del'), el('span', '', t('지금')), after);
    card.append(place, grid);
    card.addEventListener('click', () => this.showChange(i));
    return card;
  }

  private showChange(i: number): void {
    const comparing = this.comparing;
    const tab = this.host.tab();
    const changes = comparing?.report?.changes;
    if (!comparing || !tab || !changes?.length) return;
    comparing.at = (i + changes.length) % changes.length;
    this.body.querySelectorAll('.history-card').forEach((card, n) => {
      card.classList.toggle('on', n === comparing.at);
      card.setAttribute('aria-current', String(n === comparing.at));
      if (n === comparing.at) card.scrollIntoView({ block: 'nearest' });
    });
    this.compareBar(comparing);
    const change = changes[comparing.at];
    // 지운 것의 자리는 옛 문서의 것이라 지금 문서에서는 쪽·시트까지만 따라간다.
    this.host.goTo(tab, change.kind === 'removed' ? { ...change.place, cell: undefined } : change.place, change.new);
  }

  private compareBar({ entry, report, at }: NonNullable<HistoryPanel['comparing']>): void {
    const total = report?.changes.length ?? 0;
    const focused = (document.activeElement as HTMLElement | null)?.dataset.step;
    const message = el('div', 'history-msg');
    message.append(
      el('b', '', tx('{when}와 지금 문서 비교', { when: whenOf(entry.at) })),
      el(
        'span',
        '',
        !report
          ? t('바뀐 곳을 찾는 중')
          : total
            ? tx('바뀐 곳 {n}곳 중 {i}번째를 보고 있습니다', { n: total, i: at + 1 })
            : report.identical
              ? t('지금 문서와 같습니다')
              : t('글은 같습니다'),
      ),
    );
    const icon = el('span', 'history-ico');
    icon.innerHTML = svg('compare');
    const step = (name: string, iconName: string, label: string, by: number): HTMLButtonElement => {
      const b = button(iconName, label, () => this.showChange((this.comparing?.at ?? 0) + by));
      b.dataset.step = name;
      return b;
    };
    this.showBar([
      icon,
      message,
      ...(total > 1 ? [step('prev', 'up', t('이전 곳'), -1), step('next', 'down', t('다음 곳'), 1)] : []),
      button('', t('비교 끝내기'), () => this.endCompare(), 'dw-btn primary'),
    ]);
    this.bar.classList.add('comparing');
    // 맥 웹뷰는 누른 단추에 초점을 주지 않는다. 띠가 받아 두지 않으면 친 글이 문서에서 고른 글을 덮는다.
    const target = this.bar.querySelector<HTMLElement>(`[data-step="${focused ?? 'next'}"]`);
    (target ?? this.bar.querySelector<HTMLElement>('.primary'))?.focus();
  }

  // ── 되돌리기 ────────────────────────────────────
  private async goBack(entry: HistoryEntry, undoing: boolean): Promise<void> {
    const tab = this.host.tab();
    if (!tab || this.busy) return;
    if (!undoing) {
      const choice = await confirmDialog({
        title: tx('{when}의 문서로 되돌릴까요?', { when: whenOf(entry.at) }),
        message: t('지금 문서는 사라지지 않습니다. 버전 목록에 되돌리기 전으로 남고, 언제든 다시 돌아올 수 있습니다.'),
        buttons: [t('되돌리기'), t('취소')],
      });
      if (choice !== 0) return;
    }
    this.busy = true;
    try {
      const before = await withProgress(
        document.getElementById('host') as HTMLElement,
        t('되돌리는 중'),
        (async () => historyRestore(tab.record.id, entry.id, await this.host.unsaved(tab)))(),
      );
      this.leaveView();
      await this.host.reload(tab);
      // 다시 연 탭은 새 탭 객체다.
      this.shownTab = this.host.tab();
      if (!this.shownTab) return this.close();
      this.selected = '';
      this.restored = undoing ? null : { at: entry.at, before };
      if (undoing) notice(t('되돌리기를 취소했습니다'));
      await this.refresh();
    } catch (e) {
      if (!this.host.outside(tab, String(e))) {
        console.error('DW restore failed', e);
        notice(t('되돌리지 못했습니다. 지금 문서는 그대로입니다'));
      }
    } finally {
      this.busy = false;
    }
  }

  // ── 지우기 ──────────────────────────────────────
  private stopPicking(): void {
    this.picked = null;
    this.render();
  }

  private renderPicking(picked: Set<string>): void {
    this.head.innerHTML = svg('trash');
    this.head.append(el('span', 'history-title', t('지울 버전 고르기')), button('', t('그만두기'), () => this.stopPicking()));
    const total = this.entries.reduce((sum, e) => sum + e.size, 0);
    const note = el('div', 'history-note');
    note.append(
      el('span', '', tx('이 문서의 버전이 {size}를 쓰고 있습니다.', { size: sizeText(total) })),
      el('span', '', t('이름 없는 버전은 최근 30개를 두고, 더 오래된 것은 하루에 하나씩 남깁니다.')),
    );
    this.body.replaceChildren(note);
    const chosen = (): HistoryEntry[] => this.entries.filter((e) => picked.has(e.id));
    const count = el('span');
    const remove = button('trash', '', () => void this.remove(chosen()), 'dw-btn primary');
    const update = (): void => {
      const size = chosen().reduce((sum, e) => sum + e.size, 0);
      count.textContent = tx('{n}개 고름, {size}', { n: picked.size, size: sizeText(size) });
      remove.querySelector('span')!.textContent = tx('{n}개 지우기', { n: picked.size });
      remove.disabled = picked.size === 0;
    };
    this.rows((entry) => {
      const row = el('label', 'history-row history-pick');
      const box = el('input');
      box.type = 'checkbox';
      box.checked = picked.has(entry.id);
      box.addEventListener('change', () => {
        if (box.checked) picked.add(entry.id);
        else picked.delete(entry.id);
        update();
      });
      row.append(box, this.summary(entry));
      return row;
    });
    this.foot.hidden = false;
    this.foot.replaceChildren(count, remove);
    update();
  }

  private async remove(entries: HistoryEntry[]): Promise<void> {
    const tab = this.host.tab();
    if (!tab || entries.length === 0) return;
    const size = entries.reduce((sum, e) => sum + e.size, 0);
    const lines = [
      t('지운 버전은 다시 살릴 수 없습니다. 지금 문서는 바뀌지 않습니다.'),
      tx('{size}가 비워집니다.', { size: sizeText(size) }),
    ];
    if (entries.some((e) => e.kind === 'original')) lines.push(t('받은 원본도 지웁니다.'));
    const choice = await confirmDialog({
      title: tx('버전 {n}개를 지울까요?', { n: entries.length }),
      message: lines.join('\n'),
      buttons: [t('취소'), t('지우기')],
    });
    if (choice !== 1) return;
    this.picked = null;
    this.restored = null;
    await this.act(t('지우지 못했습니다'), () => historyDelete(tab.record.id, entries.map((e) => e.id)));
  }
}
