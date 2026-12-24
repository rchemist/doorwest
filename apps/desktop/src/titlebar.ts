// 위쪽 통합 제목 표시줄(모든 형식 공용): 창 단추 자리 + 형식 배지·파일 이름·편집됨 +
// 오른쪽 위험 칩 자리(W1R까지 숨김)·찾기·AI 단추(목업 Main.dc.html).
// 창 끌기는 data-tauri-drag-region="deep"으로 막대 전체에 건다. 단추와 입력 칸은 Tauri가 알아서 뺀다.
// 끌기에는 권한 core:window:allow-start-dragging이 따로 필요하다(core:default에 없다).
import { isWindows, shortcutLabel } from './platform';
import type { Menu, MenuKind } from './menu-model';
import { WinMenu } from './win-menu';
import { svg } from './icons';
import { t, tx } from './i18n';
import type { DocRecord } from './store';

export interface TitlebarHooks {
  onSearch: () => void;
  onToggleAi: () => void;
  onToggleVersions: () => void;
  /** 홈 화면의 이름 찾기 칸에 글이 바뀌었다. */
  onHomeQuery: (query: string) => void;
}

const KIND_BADGE: Record<DocRecord['kind'], string> = {
  hwp: 'HWP',
  hwpx: 'HWPX',
  pdf: 'PDF',
  docx: 'DOCX',
  doc: 'DOC',
  xlsx: 'XLSX',
  xls: 'XLS',
  pptx: 'PPTX',
  ppt: 'PPT',
  odt: 'ODT',
  ods: 'ODS',
  odp: 'ODP',
  other: '···',
};

export class Titlebar {
  readonly element: HTMLElement;
  private badgeEl: HTMLElement;
  private nameEl: HTMLElement;
  private dirtyEl: HTMLElement;
  private riskEl: HTMLElement;
  private searchBtn: HTMLButtonElement;
  private aiBtn: HTMLButtonElement;
  private verBtn: HTMLButtonElement;
  private homeSearch: HTMLElement;
  private homeInput: HTMLInputElement;
  private winMenu: WinMenu | null = null;

  constructor(hooks: TitlebarHooks) {
    this.element = document.createElement('header');
    this.element.id = 'titlebar';
    this.element.setAttribute('data-tauri-drag-region', 'deep');

    // 창 단추(닫기·축소·확대)는 macOS가 그린다(titleBarStyle Overlay). 여기에는 그 자리만
    // 비워 둔다 — 앱이 따로 그리면 실제 단추와 겹쳐 두 벌로 보인다.
    const lights = document.createElement('div');
    lights.className = 'lights';
    // Windows는 창 단추가 네이티브 제목 막대에 있어 이 자리에 앱 메뉴를 둔다.
    if (isWindows) {
      this.winMenu = new WinMenu();
      this.winMenu.element.setAttribute('data-tauri-drag-region', 'false');
    }

    const center = document.createElement('div');
    center.className = 'title-center';
    this.badgeEl = document.createElement('span');
    this.badgeEl.className = 'kind-badge';
    this.nameEl = document.createElement('span');
    this.nameEl.className = 'title-name';
    this.dirtyEl = document.createElement('span');
    this.dirtyEl.className = 'title-dirty';
    center.append(this.badgeEl, this.nameEl, this.dirtyEl);

    const right = document.createElement('div');
    right.className = 'title-right';
    this.riskEl = document.createElement('span');
    this.riskEl.className = 'chip chip-risk';
    this.riskEl.hidden = true; // W1R 위험도까지 숨김
    this.searchBtn = document.createElement('button');
    this.searchBtn.className = 'tb-btn';
    this.searchBtn.type = 'button';
    this.searchBtn.title = t('찾기');
    this.searchBtn.setAttribute('aria-label', t('찾기'));
    this.searchBtn.innerHTML = svg('find');
    this.searchBtn.addEventListener('click', hooks.onSearch);
    this.aiBtn = document.createElement('button');
    this.aiBtn.className = 'ai-btn';
    this.aiBtn.type = 'button';
    this.aiBtn.title = t('AI 패널');
    this.aiBtn.setAttribute('aria-label', t('AI 패널'));
    this.aiBtn.innerHTML = `${svg('ai')}<span>${t('AI')}</span>`;
    this.aiBtn.addEventListener('click', hooks.onToggleAi);
    this.verBtn = document.createElement('button');
    this.verBtn.className = 'ver-btn';
    this.verBtn.type = 'button';
    this.verBtn.title = t('지난 버전');
    this.verBtn.innerHTML = `${svg('clock')}<span>${t('지난 버전')}</span>`;
    this.verBtn.addEventListener('click', hooks.onToggleVersions);
    // 홈에서만 보이는 문서 이름 찾기 칸(⌘K).
    this.homeSearch = document.createElement('label');
    this.homeSearch.className = 'home-search';
    this.homeInput = document.createElement('input');
    this.homeInput.type = 'text';
    this.homeInput.placeholder = t('문서 이름으로 찾기');
    this.homeInput.setAttribute('aria-label', t('문서 이름으로 찾기'));
    this.homeInput.addEventListener('input', () => hooks.onHomeQuery(this.homeInput.value));
    this.homeInput.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        this.homeInput.value = '';
        hooks.onHomeQuery('');
        this.homeInput.blur();
      }
    });
    const kbd = document.createElement('kbd');
    kbd.textContent = shortcutLabel('⌘K');
    const lens = document.createElement('span');
    lens.className = 'home-search-ico';
    lens.innerHTML = svg('find');
    this.homeSearch.append(lens, this.homeInput, kbd);
    right.append(this.riskEl, this.homeSearch, this.searchBtn, this.verBtn, this.aiBtn);

    this.element.append(this.winMenu?.element ?? lights, center, right);
    this.setDoc(null, false);
  }

  /** Windows 메뉴의 제목 줄과, 열 때 읽을 내용. 맥은 시스템 메뉴라 아무것도 하지 않는다. */
  setMenu(kind: MenuKind, read: () => Promise<Menu[]>): void {
    if (!this.winMenu) return;
    this.winMenu.read = read;
    this.winMenu.setKind(kind);
  }

  /** 문서 표시. 없으면 이름 자리를 비운다. */
  setDoc(record: DocRecord | null, dirty: boolean): void {
    // 문서가 없으면 홈이다: 가운데 제목과 문서 찾기 단추 대신 이름 찾기 칸을 둔다.
    this.homeSearch.hidden = record !== null;
    this.searchBtn.hidden = record === null;
    this.verBtn.hidden = record === null;
    if (!record) {
      this.badgeEl.hidden = true;
      this.nameEl.textContent = '';
      this.nameEl.title = '';
      this.dirtyEl.textContent = '';
      this.searchBtn.disabled = true;
      return;
    }
    // 찾기는 지금 HWP 편집기만 한다.
    this.searchBtn.disabled = record.kind !== 'hwp' && record.kind !== 'hwpx';
    this.badgeEl.hidden = false;
    this.badgeEl.textContent = KIND_BADGE[record.kind] ?? record.kind.toUpperCase();
    this.nameEl.textContent = record.name;
    this.nameEl.title = record.path;
    this.dirtyEl.textContent = dirty ? tx(' — {s}', { s: t('편집됨') }) : '';
  }

  /** 버전 패널 열림 표시. */
  setVersionsOpen(open: boolean): void {
    this.verBtn.classList.toggle('on', open);
    this.verBtn.setAttribute('aria-pressed', String(open));
  }

  /** 홈의 이름 찾기 칸에 포커스를 준다(홈일 때만). */
  focusHomeSearch(): boolean {
    if (this.homeSearch.hidden) return false;
    this.homeInput.focus();
    this.homeInput.select();
    return true;
  }

  /** AI 패널 열림 표시. */
  setAiOpen(open: boolean): void {
    this.aiBtn.classList.toggle('on', open);
  }
}
