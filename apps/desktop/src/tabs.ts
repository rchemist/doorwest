// 탭: 문서 하나당 탭 하나. 이미 열린 경로는 새 탭 대신 그 탭을 앞으로 가져온다.
import type { DocEditor } from './editors';
import type { DocRecord } from './store';
import { svg } from './icons';
import { t } from './i18n';

export interface Tab {
  /** 탭을 가리키는 고정 아이디(MCP docId). 새 문서를 저장해 record.id가 바뀌어도 그대로다. */
  readonly docId: string;
  record: DocRecord;
  editor: DocEditor;
  element: HTMLElement;
  hostElement: HTMLElement;
}

export class TabBar {
  private tabs: Tab[] = [];
  private activeIndex = -1;
  onChange: (() => void) | null = null;
  /** 탭의 기록(파일 경로)이 생기거나 바뀌었다. */
  onRecord: ((tab: Tab) => void) | null = null;

  /** 홈 탭(맨 앞, 닫을 수 없다). 문서 탭이 하나도 앞에 없을 때 켜진다. */
  private homeTab: HTMLElement;

  constructor(
    private tabBarEl: HTMLElement,
    private hostEl: HTMLElement,
    private homeEl: HTMLElement,
  ) {
    this.homeTab = document.createElement('div');
    this.homeTab.className = 'tab home-tab';
    this.homeTab.innerHTML = `${svg('home')}<span class="tab-label">${t('홈')}</span>`;
    this.homeTab.addEventListener('click', () => this.showHome());
    this.tabBarEl.append(this.homeTab);
    this.sync();
  }

  /** 홈을 앞으로 가져온다(열린 문서 탭은 그대로 둔다). */
  showHome(): void {
    if (this.activeIndex === -1) return;
    this.activate(-1);
  }

  list(): readonly Tab[] {
    return this.tabs;
  }

  active(): Tab | null {
    return this.activeIndex >= 0 ? (this.tabs[this.activeIndex] ?? null) : null;
  }

  findByPath(path: string): Tab | null {
    return this.tabs.find((tab) => tab.record.path === path) ?? null;
  }

  dirtyTabs(): Tab[] {
    return this.tabs.filter((tab) => tab.editor.isDirty());
  }

  /** 새 탭을 만들고 앞으로 가져온다. */
  add(record: DocRecord, editor: DocEditor): Tab {
    // 미리 띄워 둔 편집기(stage)는 이미 붙은 자리를 그대로 쓴다 — iframe을 DOM에서
    // 옮기면 WebKit이 문서를 다시 읽어 미리 띄운 보람이 없어진다.
    const staged = editor.container.parentElement;
    const hostElement =
      staged && staged.classList.contains('tab-host') && staged.parentElement === this.hostEl
        ? staged
        : document.createElement('div');
    if (hostElement !== staged) {
      hostElement.className = 'tab-host';
      hostElement.append(editor.container);
      this.hostEl.append(hostElement);
    }

    const element = document.createElement('div');
    element.className = 'tab';
    const label = document.createElement('span');
    label.className = 'tab-label';
    label.textContent = record.name;
    label.title = record.path;
    const dirtyDot = document.createElement('span');
    dirtyDot.className = 'tab-dirty';
    dirtyDot.hidden = true;
    const closeBtn = document.createElement('button');
    closeBtn.className = 'tab-close';
    closeBtn.type = 'button';
    closeBtn.title = t('닫기');
    closeBtn.setAttribute('aria-label', t('닫기'));
    closeBtn.innerHTML = svg('close');
    element.append(label, dirtyDot, closeBtn);
    this.tabBarEl.append(element);

    const tab: Tab = { docId: record.id, record, editor, element, hostElement };
    element.addEventListener('click', (e) => {
      if (e.target === closeBtn || closeBtn.contains(e.target as Node)) return;
      this.activate(this.tabs.indexOf(tab));
    });
    closeBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      this.onCloseClick?.(tab);
    });

    this.tabs.push(tab);
    this.onRecord?.(tab);
    this.activate(this.tabs.length - 1);
    return tab;
  }

  /** 탭의 문서 기록(이름·경로)을 바꾸고 이름표를 맞춘다. */
  setRecord(tab: Tab, record: DocRecord): void {
    tab.record = record;
    const label = tab.element.querySelector('.tab-label') as HTMLElement;
    label.textContent = record.name;
    label.title = record.path;
    this.onRecord?.(tab);
    this.onChange?.();
  }

  /** 탭을 그 자리로 옮긴다(되돌린 문서를 다시 연 뒤 자리를 지킨다). */
  moveTo(tab: Tab, index: number): void {
    const from = this.tabs.indexOf(tab);
    if (from < 0 || index < 0 || index >= this.tabs.length || from === index) return;
    const active = this.active();
    this.tabs.splice(from, 1);
    this.tabs.splice(index, 0, tab);
    this.tabBarEl.insertBefore(tab.element, this.tabs[index + 1]?.element ?? null);
    if (active) this.activeIndex = this.tabs.indexOf(active);
    this.sync();
  }

  /** 편집기를 보이지 않는 탭 자리에 미리 붙인다(부팅을 미리 해 두는 예비 편집기용). */
  stage(editor: DocEditor): void {
    const hostElement = document.createElement('div');
    hostElement.className = 'tab-host';
    hostElement.append(editor.container);
    this.hostEl.append(hostElement);
  }

  /** 탭 닫기 클릭(더티면 확인) — main.ts가 저장·닫기를 정한다. */
  onCloseClick: ((tab: Tab) => void) | null = null;

  /** 탭을 목록에서 걷어 내고 편집기를 파괴한다. */
  remove(tab: Tab): void {
    const i = this.tabs.indexOf(tab);
    if (i < 0) return;
    this.tabs.splice(i, 1);
    tab.element.remove();
    tab.hostElement.remove();
    tab.editor.destroy();
    if (this.tabs.length === 0) {
      this.activeIndex = -1;
      this.sync();
    } else if (this.activeIndex >= this.tabs.length) {
      this.activate(this.tabs.length - 1);
    } else {
      this.activate(this.activeIndex);
    }
    this.onChange?.();
  }

  activate(index: number): void {
    this.activeIndex = index;
    this.sync();
    this.onChange?.();
  }

  /** 더티 점 표시와 앞 탭 컨테이너를 다시 그린다. */
  sync(): void {
    this.tabs.forEach((tab, i) => {
      tab.element.classList.toggle('active', i === this.activeIndex);
      tab.hostElement.classList.toggle('current', i === this.activeIndex);
      const dirty = tab.editor.isDirty();
      (tab.element.querySelector('.tab-dirty') as HTMLElement).hidden = !dirty;
    });
    this.homeTab.classList.toggle('active', this.activeIndex < 0);
    this.homeEl.hidden = this.activeIndex >= 0;
  }

  /** 더티 상태가 하나라도 생기거나 모두 사라질 때 네이티브에 알린다. */
  anyDirty(): boolean {
    return this.tabs.some((tab) => tab.editor.isDirty());
  }
}
