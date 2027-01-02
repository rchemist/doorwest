// 앱의 하나뿐인 메뉴(플랫폼 공통). 탭 종류에 맞는 앱 항목에 HWP 편집기(studio)의 메뉴를 뜻이 같은
// 것끼리 합친다. Windows는 제목 막대(win-menu.ts), 맥은 시스템 메뉴(shell.rs `menu_set`)가 그린다.
// 합치는 규칙은 여기에만 둔다.
import type { StudioMenuItem, StudioMenuNode } from './hwp-sdk';

export type MenuKind = 'home' | 'hwp' | 'office';

export interface MenuItem {
  /** `menu` 이벤트 id. studio에만 있는 항목은 `studio:<명령>`. */
  id: string;
  label: string;
  enabled: boolean;
  checked?: boolean;
  /** 맥 표기의 단축키(Windows 표시용). */
  shortcut?: string;
  /** 맥 시스템 메뉴의 가속기. studio 명령에는 달지 않는다 — studio가 그 키를 직접 처리한다. */
  accel?: string;
  /** 맥에서는 시스템 항목(오려 두기·복사·붙이기·모두 선택). */
  system?: 'cut' | 'copy' | 'paste' | 'select-all';
  /** HWP 탭에서 시스템 항목 대신 실행할 studio 명령(Windows). */
  studio?: string;
  children?: MenuNode[];
}
/** null은 구분선. */
export type MenuNode = MenuItem | null;

export interface Menu {
  id: string;
  label: string;
  items: MenuNode[];
}

export const STUDIO_PREFIX = 'studio:';

interface AppItem {
  id: string;
  label: string;
  shortcut?: string;
  accel?: string;
  system?: MenuItem['system'];
  /** 같은 뜻의 studio 명령. HWP 탭에서는 이 명령의 켜짐·체크를 따르고 studio 쪽 항목은 뺀다. */
  studio?: string;
  /** HWP 탭에만 둔다. */
  hwpOnly?: boolean;
  /** 구글 연동이 든 빌드에만 둔다. */
  google?: boolean;
}
/** 'studio'는 studio에만 있는 항목이 들어갈 자리(없으면 끝에 붙인다). */
type AppEntry = AppItem | null | 'studio';

const item = (id: string, label: string, more: Partial<AppItem> = {}): AppItem => ({ id, label, ...more });
const system = (id: 'cut' | 'copy' | 'paste' | 'select-all', label: string, shortcut: string): AppItem =>
  item(id, label, { shortcut, system: id, studio: `edit:${id}` });

/** 탭 종류와 상관없이 같은 제목·같은 앱 항목. label은 t()의 한국어 원문. */
const APP_MENUS: Array<{ id: string; label: string; entries: AppEntry[] }> = [
  {
    id: 'file',
    label: '파일',
    entries: [
      item('app:new', '새 문서', { shortcut: '⌘N', accel: 'CmdOrCtrl+N' }),
      item('app:open', '열기…', { shortcut: '⌘O', accel: 'CmdOrCtrl+O' }),
      item('app:google-open', '구글 문서 열기…', { google: true }),
      null,
      item('app:save', '저장', { shortcut: '⌘S', accel: 'CmdOrCtrl+S' }),
      item('app:save-as', '다른 이름으로 저장…', { shortcut: '⇧⌘S', accel: 'CmdOrCtrl+Shift+S' }),
      item('app:versions', '지난 버전 보기'),
      null,
      'studio',
      null,
      item('app:export', '내보내기…'),
      item('app:export-pdf', 'PDF로 내보내기…'),
      item('app:google-upload', '구글 드라이브에 올리기…', { google: true }),
      item('app:google-sign-out', '구글에서 로그아웃', { google: true }),
      item('app:print', '인쇄…', { shortcut: '⌘P', accel: 'CmdOrCtrl+P' }),
      null,
      item('app:close-tab', '탭 닫기', { shortcut: '⌘W', accel: 'CmdOrCtrl+W' }),
    ],
  },
  {
    id: 'edit',
    label: '편집',
    entries: [
      item('undo', '실행 취소', { shortcut: '⌘Z', accel: 'CmdOrCtrl+Z', studio: 'edit:undo' }),
      item('redo', '다시 실행', { shortcut: '⇧⌘Z', accel: 'CmdOrCtrl+Shift+Z', studio: 'edit:redo' }),
      null,
      system('cut', '오려 두기', '⌘X'),
      system('copy', '복사', '⌘C'),
      system('paste', '붙이기', '⌘V'),
      system('select-all', '모두 선택', '⌘A'),
      null,
      item('find', '찾기…', { shortcut: '⌘F', accel: 'CmdOrCtrl+F', studio: 'edit:find' }),
    ],
  },
  {
    id: 'view',
    label: '보기',
    entries: [
      item('toggle-side', '사이드바', { shortcut: '⌥⌘S', accel: 'Control+Command+S' }),
      item('toggle-thumbs', '쪽 목록'),
      item('toggle-ai', 'AI 패널', { shortcut: '⌥⌘A', accel: 'Control+Command+A' }),
      null,
      item('zoom-in', '확대', { shortcut: '⌘=', accel: 'CmdOrCtrl+=', studio: 'view:zoom-in' }),
      item('zoom-out', '축소', { shortcut: '⌘-', accel: 'CmdOrCtrl+-', studio: 'view:zoom-out' }),
      item('zoom-actual', '실제 크기', { shortcut: '⌘0', accel: 'CmdOrCtrl+0', studio: 'view:zoom-100' }),
      item('zoom-fit', '쪽 맞춤', { studio: 'view:zoom-fit-page' }),
    ],
  },
  {
    id: 'insert',
    label: '삽입',
    entries: [
      item('insert-table', '표', { studio: 'table:create' }),
      item('insert-image', '그림', { studio: 'insert:image' }),
      item('insert-textbox', '글상자', { studio: 'insert:textbox' }),
      item('insert-shape', '도형', { studio: 'insert:shape' }),
      null,
      item('insert-footnote', '각주', { studio: 'insert:footnote' }),
      item('insert-page-number', '쪽 번호', { studio: 'page:page-number' }),
      item('insert-header', '머리말', { studio: 'page:header-create' }),
      item('insert-footer', '꼬리말', { studio: 'page:footer-create', hwpOnly: true }),
    ],
  },
  {
    id: 'format',
    label: '서식',
    entries: [
      item('bold', '굵게', { shortcut: '⌘B', studio: 'format:bold' }),
      item('italic', '기울임', { shortcut: '⌘I', studio: 'format:italic' }),
      item('underline', '밑줄', { shortcut: '⌘U', studio: 'format:underline' }),
      item('strike', '취소선', { studio: 'format:strikethrough' }),
      null,
      item('align-left', '왼쪽 정렬', { studio: 'format:align-left' }),
      item('align-center', '가운데 정렬', { studio: 'format:align-center' }),
      item('align-right', '오른쪽 정렬', { studio: 'format:align-right' }),
      item('align-justify', '양쪽 정렬', { studio: 'format:align-justify' }),
      null,
      item('bullet', '글머리표', { studio: 'format:toggle-bullet' }),
      item('numbering', '문단 번호', { studio: 'format:toggle-numbering' }),
      null,
      item('size-up', '글자 크게', { studio: 'format:font-size-increase' }),
      item('size-down', '글자 작게', { studio: 'format:font-size-decrease' }),
    ],
  },
];

/** studio에만 있는 메뉴 제목. studio가 뜨기 전에도 자리를 둔다(항목이 없으면 꺼진 제목). */
const STUDIO_MENUS: Array<[id: string, label: string]> = [
  ['page', '쪽'],
  ['table', '표'],
  ['tool', '도구'],
];

/** Windows의 도움말 메뉴. 맥은 앱 메뉴와 도움말 메뉴(shell.rs)에 같은 항목이 있다. */
const HELP: AppItem[] = [
  item('about', '도어웨스트에 관하여'),
  item('settings', '설정…', { shortcut: '⌘,' }),
  item('connect-agents', '다른 AI 앱에 연결…'),
  item('licenses', '오픈소스 라이선스…'),
];

/** 앱이 맡는 수명주기·제품 정보라 studio 쪽 것은 늘 뺀다. */
const APP_OWNED = [
  'file:new-doc',
  'file:open',
  'file:save',
  'file:save-as',
  'file:print',
  'file:print-to-pdf',
  'file:about',
];
/** studio 항목의 `menu` 이벤트 id. 같은 명령도 실행 값이 다르면 다른 id다. */
function studioId(command: string, params?: Record<string, string>): string {
  const query = new URLSearchParams(params);
  query.sort();
  return STUDIO_PREFIX + command + (params ? `?${query}` : '');
}

/** studioId의 반대. studio 항목이 아니면 null. */
export function parseStudioId(id: string): { command: string; params?: Record<string, string> } | null {
  if (!id.startsWith(STUDIO_PREFIX)) return null;
  const [command, query] = id.slice(STUDIO_PREFIX.length).split('?');
  return { command, ...(query ? { params: Object.fromEntries(new URLSearchParams(query)) } : {}) };
}

/** studio 이름 끝의 니모닉 글자를 뗀다: "찾아 바꾸기(E)", "줄/칸 추가하기(I)...". */
const plain = (label: string): string => label.replace(/\s*\([A-Z]\)(?=(\.\.\.|…)?$)/, '');

/** studio 모델 전체에서 명령별 상태를 찾는다. */
function commandStates(model: StudioMenuNode[]): Map<string, StudioMenuItem> {
  const states = new Map<string, StudioMenuItem>();
  const walk = (items: StudioMenuItem[]): void => {
    for (const i of items) {
      if (i.commandId && !states.has(i.commandId)) states.set(i.commandId, i);
      if (i.submenu) walk(i.submenu);
    }
  };
  for (const menu of model) walk(menu.items);
  return states;
}

/** 앞·뒤·겹친 구분선을 지운다. */
function tidy(items: MenuNode[]): MenuNode[] {
  const out: MenuNode[] = [];
  for (const i of items) if (i || (out.length > 0 && out[out.length - 1])) out.push(i);
  if (out.length > 0 && !out[out.length - 1]) out.pop();
  return out;
}

/** studio에만 있는 항목. 하위 메뉴의 켜짐은 studio처럼 켜진 항목이 하나라도 있는지로 본다
 * (모델의 값은 studio 자기 메뉴를 열 때만 갱신된다). */
function studioNodes(items: StudioMenuItem[], drop: Set<string>, t: (ko: string) => string): MenuNode[] {
  const out: MenuNode[] = [];
  for (const i of items) {
    if (i.separator) {
      out.push(null);
      continue;
    }
    if (i.submenu) {
      const children = studioNodes(i.submenu, drop, t);
      if (children.length === 0) continue;
      out.push({ id: `sub:${i.label}`, label: plain(i.label), enabled: children.some((c) => c?.enabled), children });
      continue;
    }
    const cmd = i.commandId;
    if (!cmd || drop.has(cmd)) continue;
    out.push({
      id: studioId(cmd, i.params),
      // 시스템 메뉴와 제목 막대는 굵은 글씨로 구별할 수 없어 이름에 적는다.
      label: i.bold ? `${plain(i.label)} (${t('굵게')})` : plain(i.label),
      enabled: i.enabled,
      ...(i.checked ? { checked: true } : {}),
    });
  }
  return tidy(out);
}

/** 탭 종류의 메뉴. model은 HWP 편집기의 메뉴 — 뜨는 중이거나 실패했으면 null. */
export function buildMenus(kind: MenuKind, model: StudioMenuNode[] | null, t: (ko: string) => string, google = false): Menu[] {
  const hwp = kind === 'hwp';
  const studio = hwp ? (model ?? []) : [];
  const states = commandStates(studio);
  const mine = (e: AppEntry): e is AppItem => e !== null && e !== 'studio' && (hwp || !e.hwpOnly) && (google || !e.google);
  // 앱 항목과 뜻이 같은 studio 명령은 어느 메뉴에 있든 한 번만 보인다.
  const drop = new Set(APP_OWNED);
  for (const menu of APP_MENUS) for (const e of menu.entries) if (mine(e) && e.studio) drop.add(e.studio);
  // 편집 용지는 파일과 쪽 메뉴에 다른 명령으로 있다.
  if (states.has('file:page-setup')) drop.add('page:setup');

  const appItem = (e: AppItem): MenuItem => {
    const state = hwp && e.studio ? states.get(e.studio) : undefined;
    const { studio: command, hwpOnly: _, google: __, ...rest } = e;
    return {
      ...rest,
      label: t(e.label),
      // 편집기 동작은 편집기가 없으면 끈다. 메뉴에 없는 studio 명령(취소선 등)은 켠 채 둔다.
      enabled: hwp && command ? model !== null && (state?.enabled ?? true) : true,
      ...(state?.checked ? { checked: true } : {}),
      ...(hwp && e.system ? { studio: command } : {}),
    };
  };
  const extras = (id: string): MenuNode[] => studioNodes(studio.find((m) => m.menuId === id)?.items ?? [], drop, t);

  const menus: Menu[] = APP_MENUS.map((menu) => {
    const added = extras(menu.id);
    const items: MenuNode[] = [];
    let placed = false;
    for (const e of menu.entries) {
      if (e === 'studio') {
        items.push(...added);
        placed = true;
      } else if (e === null) items.push(null);
      else if (mine(e)) items.push(appItem(e));
    }
    if (!placed) items.push(null, ...added);
    return { id: menu.id, label: t(menu.label), items: tidy(items) };
  });
  if (hwp) {
    for (const [id, label] of STUDIO_MENUS) menus.push({ id, label: t(label), items: extras(id) });
    // 모르는 studio 메뉴가 생겨도 잃지 않는다.
    for (const menu of studio) {
      if (!menus.some((m) => m.id === menu.menuId)) menus.push({ id: menu.menuId, label: menu.label, items: extras(menu.menuId) });
    }
  }
  menus.push({ id: 'help', label: t('도움말'), items: HELP.map(appItem) });
  return menus;
}

/** 맥 시스템 메뉴에 보낼 모양. 도움말은 shell.rs가 그린다. 꺼진 메뉴 항목의 가속기는 먹히지
 * 않으므로, 상태가 늦게 와도 단축키를 잃지 않게 가속기가 있는 항목은 끄지 않는다. */
export function forMac(menus: Menu[]): Menu[] {
  const keep = (items: MenuNode[]): MenuNode[] =>
    items.map((i) =>
      i && { ...i, enabled: i.accel ? true : i.enabled, ...(i.children ? { children: keep(i.children) } : {}) },
    );
  return menus.filter((m) => m.id !== 'help').map((m) => ({ ...m, items: keep(m.items) }));
}

/** 몰아서 한 번 읽어 그린다. 그 사이 탭이 바뀌었거나 더 새 요청이 있으면 늦은 답은 버리고,
 * 같은 내용은 다시 그리지 않는다. */
export function menuRefresher<T>(deps: {
  delayMs: number;
  /** 지금 탭(같은 값인지로만 본다). */
  target: () => unknown;
  read: () => Promise<T>;
  apply: (value: T) => void;
}): { request: () => void; forget: () => void } {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let seq = 0;
  let last: string | null = null;
  const run = async (): Promise<void> => {
    const mine = ++seq;
    const target = deps.target();
    const value = await deps.read();
    if (mine !== seq || target !== deps.target()) return;
    const key = JSON.stringify(value);
    if (key === last) return;
    last = key;
    deps.apply(value);
  };
  return {
    request() {
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        void run();
      }, deps.delayMs);
    },
    /** 다음 번은 내용이 같아도 다시 그린다(맥은 체크 항목을 누르면 표시가 저 혼자 뒤집힌다). */
    forget() {
      last = null;
    },
  };
}
