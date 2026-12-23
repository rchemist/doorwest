// Windows 제목 막대의 메뉴와 단축키(맥의 시스템 메뉴 자리). 내용은 menu-model.ts가 만들고, 여기는
// 그리고 고른 항목을 `menu` 이벤트 {id}로 보내 main.ts의 처리기를 그대로 쓴다.
// 메뉴를 열어도 편집기의 초점·선택은 옮기지 않는다. 방향 키는 초점이 있는 문서에서 먼저 가로챈다.
import { emit } from '@tauri-apps/api/event';
import { nativePaste } from './native-paste';
import { shortcutLabel } from './platform';
import { t } from './i18n';
import { buildMenus, STUDIO_PREFIX, type Menu, type MenuItem, type MenuKind, type MenuNode } from './menu-model';

/** 자판 자리(e.code) → 명령. 한글 입력 상태에서도 같은 자리를 읽는다. */
const CTRL: Record<string, string> = {
  Comma: 'settings',
  KeyN: 'app:new',
  KeyO: 'app:open',
  KeyS: 'app:save',
  KeyW: 'app:close-tab',
  KeyP: 'app:print',
  KeyZ: 'undo',
  KeyY: 'redo',
  KeyF: 'find',
  Equal: 'zoom-in',
  NumpadAdd: 'zoom-in',
  Minus: 'zoom-out',
  NumpadSubtract: 'zoom-out',
  Digit0: 'zoom-actual',
  Numpad0: 'zoom-actual',
};
const CTRL_SHIFT: Record<string, string> = { KeyS: 'app:save-as', KeyZ: 'redo', Equal: 'zoom-in' };
const CTRL_ALT: Record<string, string> = { KeyS: 'toggle-side', KeyA: 'toggle-ai' };

const send = (id: string): void => void emit('menu', { id });

/** 클립보드·모두 선택은 HWP면 studio 명령, 그 밖에는 초점 있는 곳에서 한다. 나머지는 main.ts로 간다. */
function run(item: MenuItem): void {
  const { id, system, studio } = item;
  if (studio) send(STUDIO_PREFIX + studio);
  else if (system === 'cut' || system === 'copy') document.execCommand(system);
  else if (system === 'paste') nativePaste();
  else if (system === 'select-all') {
    // Office 입력 칸은 Ctrl+A를 문서의 모두 선택으로 읽는다(office-input.ts).
    const key = new KeyboardEvent('keydown', { key: 'a', code: 'KeyA', ctrlKey: true, bubbles: true, cancelable: true });
    if (document.activeElement?.dispatchEvent(key) !== false) document.execCommand('selectAll');
  } else send(id);
}

/** 키보드로 고를 수 있는 줄(꺼진 줄과 구분선은 건너뛴다). */
const rowsOf = (panel: Element): HTMLElement[] =>
  [...panel.querySelectorAll<HTMLElement>(':scope > .menu-row:not(.disabled)')];

export class WinMenu {
  readonly element = document.createElement('div');
  /** 지금 탭의 메뉴를 읽는다(열 때마다 — 켜짐·체크가 그 순간의 것이다). */
  read: (() => Promise<Menu[]>) | null = null;
  private pop: HTMLElement | null = null;
  private anchor: HTMLButtonElement | null = null;
  private home = true;
  private bound = new WeakSet<Window>();
  private opening = 0;

  constructor() {
    this.element.className = 'win-menu';
    this.element.setAttribute('role', 'menubar');
    this.setKind('home');
    this.bind(window);
    // 편집기 iframe 안의 키·누름은 바깥 문서에 오지 않는다. 초점이 옮겨 갈 때 그 문서에도 건다.
    window.addEventListener('blur', () => this.bindFrames());
  }

  private bind(target: Window): void {
    if (this.bound.has(target)) return;
    this.bound.add(target);
    // 열린 메뉴의 방향 키는 편집기보다 먼저 받는다(capture). 단축키는 글자 입력이 먼저 받고
    // (preventDefault) 남은 키만 본다.
    target.addEventListener('keydown', this.onMenuKey, true);
    target.addEventListener('keydown', this.onShortcut);
    target.addEventListener('mousedown', this.onOutside, true);
  }

  private bindFrames(): void {
    for (const frame of document.querySelectorAll('iframe')) {
      if (frame.contentDocument && frame.contentWindow) this.bind(frame.contentWindow);
    }
  }

  private onOutside = (e: Event): void => {
    const target = e.target as Node;
    if (!this.pop?.contains(target) && !this.element.contains(target)) this.close();
  };

  private onShortcut = (event: Event): void => {
    const e = event as KeyboardEvent;
    if (e.defaultPrevented || !e.ctrlKey || e.metaKey) return;
    if (e.altKey && e.shiftKey) return;
    const id = (e.altKey ? CTRL_ALT : e.shiftKey ? CTRL_SHIFT : CTRL)[e.code];
    if (!id) return;
    // 홈에서 이름 찾기 칸의 되돌리기는 그 칸의 것이다.
    if (this.home && (id === 'undo' || id === 'redo')) return;
    e.preventDefault();
    if (!e.repeat || id.startsWith('zoom') || id === 'undo' || id === 'redo') send(id);
  };

  private onMenuKey = (event: Event): void => {
    const e = event as KeyboardEvent;
    if (!this.anchor) {
      // F10: 첫 메뉴를 연다.
      if (e.key === 'F10' && !e.altKey && !e.ctrlKey && !e.shiftKey) {
        e.preventDefault();
        e.stopPropagation();
        void this.open(this.titles()[0], true);
      }
      return;
    }
    const current = this.pop?.querySelector<HTMLElement>('.menu-row.current:not(:has(.menu-row.current))') ?? null;
    const panel = current?.parentElement ?? this.pop;
    switch (e.key) {
      case 'F10':
        this.close();
        break;
      case 'Escape':
        if (panel?.classList.contains('menu-sub')) this.highlight(panel.parentElement);
        else this.close();
        break;
      case 'ArrowDown':
      case 'ArrowUp': {
        if (!panel) break;
        const rows = rowsOf(panel);
        const step = e.key === 'ArrowDown' ? 1 : -1;
        const at = current ? rows.indexOf(current) : step > 0 ? -1 : 0;
        this.highlight(rows[(at + step + rows.length) % rows.length] ?? null);
        break;
      }
      case 'ArrowRight':
        if (current?.classList.contains('has-sub')) this.enter(current);
        else this.move(1);
        break;
      case 'ArrowLeft': {
        const parent = panel?.classList.contains('menu-sub') ? panel.parentElement : null;
        if (parent) this.highlight(parent);
        else this.move(-1);
        break;
      }
      case 'Enter':
        if (current?.classList.contains('has-sub')) this.enter(current);
        else current?.click();
        break;
      case 'Tab':
        this.close();
        return;
      default:
        // 메뉴가 열려 있는 동안 친 글자는 문서에 넣지 않는다.
        break;
    }
    e.preventDefault();
    e.stopPropagation();
  };

  private titles(): HTMLButtonElement[] {
    return [...this.element.querySelectorAll<HTMLButtonElement>('.menubar-title:not(:disabled)')];
  }

  private move(step: number): void {
    const titles = this.titles();
    const at = titles.indexOf(this.anchor!);
    void this.open(titles[(at + step + titles.length) % titles.length], true);
  }

  private enter(row: HTMLElement): void {
    this.showSub(row);
    const sub = row.querySelector(':scope > .menu-sub');
    if (sub) this.highlight(rowsOf(sub)[0] ?? null);
  }

  private highlight(row: HTMLElement | null): void {
    if (!this.pop || !row) return;
    for (const el of this.pop.querySelectorAll('.current')) el.classList.remove('current');
    // 하위 메뉴 안의 줄이면 거기까지의 윗줄도 고른 것으로 둔다.
    for (let el: HTMLElement | null = row; el && el !== this.pop; el = el.parentElement) {
      if (el.classList.contains('menu-row')) el.classList.add('current');
    }
    // 고른 줄의 조상이 아닌 하위 메뉴는 접는다.
    for (const el of this.pop.querySelectorAll('.expanded')) {
      if (el === row || !el.contains(row)) el.classList.remove('expanded');
    }
    row.scrollIntoView({ block: 'nearest' });
  }

  /** 하위 메뉴는 고정 위치로 놓는다 — 스크롤하는 윗 메뉴에 잘리지 않게. */
  private showSub(row: HTMLElement): void {
    const sub = row.querySelector<HTMLElement>(':scope > .menu-sub');
    if (!sub) return;
    this.highlight(row);
    row.classList.add('expanded');
    const box = row.getBoundingClientRect();
    const { width, height } = sub.getBoundingClientRect();
    const left = box.right + width > window.innerWidth - 8 ? box.left - width : box.right;
    sub.style.left = `${Math.max(8, Math.round(left))}px`;
    sub.style.top = `${Math.max(8, Math.round(Math.min(box.top - 6, window.innerHeight - height - 8)))}px`;
  }

  /** 지금 탭의 종류에 맞는 제목 줄. 항목이 아직 없는 제목(편집기가 뜨는 중)은 끈다. */
  setKind(kind: MenuKind): void {
    this.home = kind === 'home';
    if (this.element.dataset.kind === kind) {
      void this.enableTitles();
      return;
    }
    this.element.dataset.kind = kind;
    this.close();
    this.element.replaceChildren(
      ...buildMenus(kind, null, t).map((menu) => {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'menubar-title';
        btn.textContent = menu.label;
        btn.dataset.menu = menu.id;
        btn.disabled = menu.items.length === 0;
        btn.setAttribute('aria-haspopup', 'menu');
        // 편집기의 초점과 선택을 빼앗지 않는다(복사·붙이기가 그곳에서 돈다).
        btn.addEventListener('mousedown', (e) => e.preventDefault());
        btn.addEventListener('click', () => {
          if (this.anchor === btn) this.close();
          else void this.open(btn);
        });
        btn.addEventListener('mouseenter', () => {
          if (this.anchor && this.anchor !== btn && !btn.disabled) void this.open(btn);
        });
        return btn;
      }),
    );
    void this.enableTitles();
  }

  private async enableTitles(): Promise<void> {
    const kind = this.element.dataset.kind;
    const menus = await this.read?.();
    if (!menus || this.element.dataset.kind !== kind) return;
    for (const btn of this.element.querySelectorAll<HTMLButtonElement>('.menubar-title')) {
      btn.disabled = !menus.find((m) => m.id === btn.dataset.menu)?.items.length;
    }
  }

  close(): void {
    this.opening += 1;
    this.pop?.remove();
    this.anchor?.classList.remove('open');
    this.pop = null;
    this.anchor = null;
  }

  private async open(anchor: HTMLButtonElement | undefined, keyboard = false): Promise<void> {
    if (!anchor || !this.read) return;
    this.close();
    this.bindFrames();
    this.anchor = anchor;
    anchor.classList.add('open');
    const mine = this.opening;
    const menu = (await this.read()).find((m) => m.id === anchor.dataset.menu);
    // 읽는 사이 닫았거나 다른 메뉴를 열었다.
    if (mine !== this.opening || !menu) return;
    const pop = this.panel(menu.items);
    const box = anchor.getBoundingClientRect();
    pop.style.top = `${Math.round(box.bottom + 2)}px`;
    pop.style.left = `${Math.round(box.left)}px`;
    pop.addEventListener('mousedown', (e) => e.preventDefault());
    document.body.append(pop);
    // 창 오른쪽을 넘으면 안으로 당긴다.
    const over = pop.getBoundingClientRect().right - window.innerWidth + 8;
    if (over > 0) pop.style.left = `${Math.max(8, Math.round(box.left - over))}px`;
    this.pop = pop;
    if (keyboard) this.highlight(rowsOf(pop)[0] ?? null);
  }

  private panel(items: MenuNode[]): HTMLElement {
    const pop = document.createElement('div');
    pop.className = 'menu-pop';
    pop.setAttribute('role', 'menu');
    // 체크 칸은 켜진 항목이 하나라도 있을 때만 둔다(맥 메뉴와 같다).
    if (items.some((i) => i?.checked)) pop.classList.add('has-checks');
    for (const item of items) {
      // 하위 메뉴를 품으므로 button이 아닌 div로 둔다(button 안의 button은 클릭이 엉킨다).
      const row = document.createElement('div');
      pop.append(row);
      if (!item) {
        row.className = 'menu-sep';
        row.setAttribute('role', 'separator');
        continue;
      }
      row.className = 'menu-row';
      row.setAttribute('role', 'menuitem');
      row.dataset.id = item.id;
      if (item.checked) {
        row.classList.add('checked');
        row.setAttribute('aria-checked', 'true');
      }
      if (!item.enabled) {
        row.classList.add('disabled');
        row.setAttribute('aria-disabled', 'true');
      }
      const name = document.createElement('span');
      name.className = 'menu-label';
      name.textContent = item.label;
      row.append(name);
      if (item.shortcut) {
        const key = document.createElement('span');
        key.className = 'menu-shortcut';
        key.textContent = shortcutLabel(item.shortcut);
        row.append(key);
      }
      if (item.children) {
        row.classList.add('has-sub');
        row.setAttribute('aria-haspopup', 'menu');
        const sub = this.panel(item.children);
        sub.classList.add('menu-sub');
        row.append(sub);
      }
      row.addEventListener('mouseenter', () => {
        if (!item.enabled) return;
        if (item.children) this.showSub(row);
        else this.highlight(row);
      });
      row.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!item.enabled || item.children) return;
        this.close();
        run(item);
      });
    }
    return pop;
  }
}
