// 폴더 화면·고르기·옮기기·지우기·이름 시트. 행 만들기는 home-list.ts,
// 목록 읽기·쓰기 래퍼는 docs.ts(W1)·folder-model.ts를 쓴다.
import {
  refreshChecks, renderDocRows, renderFolderRows, setHomeActions, setRowsGone, showUndoToast,
} from './home-list.ts';
import type { HomeActions } from './home-list.ts';
import {
  childrenOf, countInSubtree, docFolderOf, docsIn, folderById, moveDisabledTargets, parentPathLabel,
  sortDocs, topLevelDocs, validateFolderName,
} from './folder-model.ts';
import type { DocItem, DocSort, Folder } from './folder-model.ts';
import {
  createFolder, deleteDoc, deleteFolder, listDocs, listFolders, moveDocs, moveFolders, renameFolder, setFavorite, storeErrKind,
} from './docs.ts';
import { startThumbBackfill, stopThumbBackfill } from './thumbs.ts';
import { t, tc } from './i18n.ts';
import { pruneDeadlines } from './deadline-store.ts';

export type { DocSort };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const SORT_HOME_KEY = 'dw.sort.home';
const SORT_FOLDERS_KEY = 'dw.sort.folders';
const SORTS: DocSort[] = ['recent', 'name', 'modified'];
const sortLabel = (s: DocSort): string =>
  s === 'name' ? t("이름순") : s === 'modified' ? t("고친 순") : t("최근 연 순");

function loadSort(key: string): DocSort {
  try {
    const v = localStorage.getItem(key);
    return SORTS.includes(v as DocSort) ? (v as DocSort) : 'recent';
  } catch { return 'recent'; }
}
function saveSort(key: string, s: DocSort): void {
  try { localStorage.setItem(key, s); } catch { /* 기억만 못 한다 */ }
}
export const homeSort = (): DocSort => loadSort(SORT_HOME_KEY);
export const folderSort = (): DocSort => loadSort(SORT_FOLDERS_KEY);

export type FolderUiHooks = {
  actions: HomeActions;
  /** 현재 폴더(맨 위는 null). [+]·스캔 새 문서가 들어갈 곳. */
  currentFolder: () => string | null;
  /** 폴더로 들어가거나 나온다(맨 위는 null). 고르기는 푼다. */
  enterFolder: (id: string | null) => void;
  /** 목록을 다시 읽어 그린다. */
  reload: () => void;
};

let hooks: FolderUiHooks | null = null;
let lastDocs: DocItem[] = [];
let lastFolders: Folder[] = [];

// ── 고르기 상태 ──────────────────────────────────────────────

let selecting = false;
let selDocs = new Set<string>();
let selFolders = new Set<string>();

export const isSelecting = (): boolean => selecting;
export const isSelected = (kind: 'doc' | 'folder', id: string): boolean =>
  kind === 'doc' ? selDocs.has(id) : selFolders.has(id);

function updateSelectBars(): void {
  const bar = $('select-top');
  const bottom = $('select-bottom');
  bar.hidden = !selecting;
  bottom.hidden = !selecting;
  // [+] 단추(id btn-open): 고르는 중에만 숨긴다. 폴더 화면에서 연 문서는 그 폴더에 들어간다.
  ($('btn-open') as HTMLElement).hidden = selecting;
  const n = selDocs.size + selFolders.size;
  bar.querySelector('.sel-count')!.textContent = t("{n}개 고름", { n });
  const favBtn = bottom.querySelector<HTMLButtonElement>('[data-sel="fav"]')!;
  favBtn.disabled = selDocs.size === 0;
}

export function startSelect(): void {
  if (selecting) return;
  selecting = true;
  selDocs = new Set();
  selFolders = new Set();
  refreshChecks();
  updateSelectBars();
}

export function cancelSelect(): void {
  if (!selecting) return;
  selecting = false;
  selDocs = new Set();
  selFolders = new Set();
  refreshChecks();
  updateSelectBars();
}

/** Android 뒤로 가기: 고르는 중이면 끝내고 true. */
export function closeSelectForBack(): boolean {
  if (!selecting) return false;
  cancelSelect();
  return true;
}

export function toggleSel(kind: 'doc' | 'folder', id: string): void {
  const set = kind === 'doc' ? selDocs : selFolders;
  if (set.has(id)) set.delete(id);
  else set.add(id);
  refreshChecks();
  updateSelectBars();
}

function selectAllVisible(): void {
  const root = currentRoot();
  root.querySelectorAll<HTMLLIElement>('li[data-id]').forEach((li) => {
    const kind = li.dataset.kind as 'doc' | 'folder';
    (kind === 'doc' ? selDocs : selFolders).add(li.dataset.id!);
  });
  refreshChecks();
  updateSelectBars();
}

// ── 틀(툴바·폴더 화면·고르기 막대) ───────────────────────────

const CHEV = '<svg class="chev" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 6l6 6-6 6"/></svg>';
const BACK = '<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 18l-6-6 6-6"/></svg>';
const CHECK = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>';
const PLUS = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14"/><path d="M5 12h14"/></svg>';

function currentRoot(): HTMLElement {
  return $('folder-view').hidden ? $('home-scroll') : $('folder-view');
}

let framed = false;
/** 홈 틀에 도구막대·폴더 칸·폴더 화면·고르기 막대를 한 번만 얹는다. */
export function frameOnce(h: FolderUiHooks): void {
  hooks = h;
  setHomeActions(h.actions);
  if (framed) return;
  framed = true;
  const home = $('home');
  const head = home.querySelector('.home-head')!;
  const tools = document.createElement('div');
  tools.id = 'home-tools';
  tools.innerHTML = `
    <button type="button" class="tool-btn" data-tool="new">${PLUS}<span>${t("새 폴더")}</span></button>
    <span class="spacer"></span>
    <button type="button" class="tool-btn sort-btn" data-tool="sort"><span class="sort-name"></span>${CHEV}</button>
    <button type="button" class="tool-btn" data-tool="select"><span>${t("고르기")}</span></button>`;
  head.after(tools);
  tools.querySelector('[data-tool="new"]')!.addEventListener('click', () => openNewFolderSheet(h.currentFolder()));
  tools.querySelector('[data-tool="select"]')!.addEventListener('click', startSelect);
  tools.querySelector('[data-tool="sort"]')!.addEventListener('click', () =>
    openSortSheet(homeSort(), (s) => { saveSort(SORT_HOME_KEY, s); h.reload(); }));

  const title = home.querySelector('.home-title')!;
  const folderSec = document.createElement('div');
  folderSec.className = 'dw-sec';
  folderSec.id = 'folder-sec';
  folderSec.innerHTML = `<p class="fav-label" id="folder-label">${t("폴더")}</p><ul id="folder-list" class="recents"></ul>`;
  title.before(folderSec);

  const view = document.createElement('div');
  view.id = 'folder-view';
  view.hidden = true;
  view.innerHTML = `
    <header class="folder-head">
      <button type="button" class="icon-btn" id="folder-back" aria-label="${t("뒤로")}">${BACK}</button>
      <div class="title"><span id="folder-name"></span><span id="folder-sub"></span></div>
      <span class="icon-spacer"></span>
    </header>
    <div class="folder-tools">
      <button type="button" class="tool-btn" data-tool="new">${PLUS}<span>${t("새 폴더")}</span></button>
      <span class="spacer"></span>
      <button type="button" class="tool-btn sort-btn" data-tool="sort"><span class="sort-name"></span>${CHEV}</button>
      <button type="button" class="tool-btn" data-tool="select"><span>${t("고르기")}</span></button>
    </div>
    <div id="folder-scroll" class="home-scroll">
      <div class="dw-sec" id="folder-sub-sec"><ul id="folder-sub-list" class="recents"></ul></div>
      <p id="folder-docs-empty" class="empty" hidden>${t("비어 있어요")}</p>
      <div class="dw-sec" id="folder-doc-sec"><ul id="folder-doc-list" class="recents"></ul></div>
    </div>`;
  home.appendChild(view);
  view.querySelector('#folder-back')!.addEventListener('click', () => goParent());
  view.querySelector('[data-tool="new"]')!.addEventListener('click', () => openNewFolderSheet(h.currentFolder()));
  view.querySelector('[data-tool="select"]')!.addEventListener('click', startSelect);
  view.querySelector('[data-tool="sort"]')!.addEventListener('click', () =>
    openSortSheet(folderSort(), (s) => { saveSort(SORT_FOLDERS_KEY, s); h.reload(); }));

  const top = document.createElement('div');
  top.id = 'select-top';
  top.hidden = true;
  top.innerHTML = `
    <span class="sel-count" role="status"></span>
    <span class="spacer"></span>
    <button type="button" class="tool-btn" data-sel="all">${t("모두")}</button>
    <button type="button" class="tool-btn" data-sel="done">${t("완료")}</button>`;
  home.appendChild(top);
  top.querySelector('[data-sel="all"]')!.addEventListener('click', selectAllVisible);
  top.querySelector('[data-sel="done"]')!.addEventListener('click', cancelSelect);

  const bottom = document.createElement('div');
  bottom.id = 'select-bottom';
  bottom.hidden = true;
  bottom.innerHTML = `
    <button type="button" class="sel-act" data-sel="move"><span>${t("옮기기")}</span></button>
    <button type="button" class="sel-act" data-sel="fav"><span>${t("즐겨찾기")}</span></button>
    <button type="button" class="sel-act" data-sel="del"><span>${tc("고르기", "지우기")}</span></button>`;
  home.appendChild(bottom);
  bottom.querySelector('[data-sel="move"]')!.addEventListener('click', moveSelection);
  bottom.querySelector('[data-sel="fav"]')!.addEventListener('click', favSelection);
  bottom.querySelector('[data-sel="del"]')!.addEventListener('click', () => void deleteSelection());
}

function goParent(): void {
  if (!hooks) return;
  const cur = hooks.currentFolder();
  if (cur == null) { hooks.enterFolder(null); return; }
  const f = folderById(lastFolders).get(cur);
  hooks.enterFolder(f?.parent ?? null);
}

/** Android 뒤로 가기·폴더 화면 뒤로 단추: 상위로. 맨 위 폴더면 홈으로. */
export function leaveFolderScreen(): void {
  goParent();
}

// ── 홈·폴더 그리기 ───────────────────────────────────────────

export type HomeData = { docs: DocItem[]; folders: Folder[] };

/** 목록을 읽는다. 폴더 명령이 아직 없으면(Rust W1 전) 폴더는 빈 채로 둔다. */
export async function loadHomeData(): Promise<HomeData> {
  const docs = (await listDocs()) as DocItem[];
  let folders: Folder[] = [];
  try {
    folders = await listFolders();
  } catch (e) { console.error('dw folders not ready', e); }
  return { docs, folders };
}

function countsOf(docs: DocItem[], folders: Folder[]): Map<string, number> {
  const m = new Map<string, number>();
  for (const f of folders) m.set(f.id, countInSubtree(docs, folders, f.id));
  return m;
}

/** 홈 세 칸: 즐겨찾기 → 폴더 → 최근 문서(폴더에 든 문서도, 부제에 폴더 이름). */
export function renderHome(data: HomeData): void {
  lastDocs = data.docs;
  lastFolders = data.folders;
  pruneDeadlines(data.docs.map((d) => d.id));
  cancelSelect();
  $('folder-view').hidden = true;
  $('home-scroll').hidden = false;
  ($('btn-open') as HTMLElement).hidden = false;
  startThumbBackfill(data.docs);
  const byId = folderById(data.folders);
  const favs = data.docs.filter((d) => d.favorite);
  const rest = sortDocs(data.docs.filter((d) => !d.favorite), homeSort());
  const tops = childrenOf(data.folders).get('') ?? [];
  ($('home-tools')!.querySelector('.sort-name') as HTMLElement).textContent = `${t("정렬")}: ${sortLabel(homeSort())}`;
  $('fav-label').hidden = favs.length === 0;
  $('folder-label').hidden = tops.length === 0;
  renderDocRows($('fav-list'), favs, { fav: true });
  renderFolderRows($('folder-list'), tops, countsOf(data.docs, data.folders));
  // 최근 문서에는 폴더에 든 문서도 나온다. 부제에 폴더 이름을 덧붙인다.
  renderDocRows($('recents'), rest, {
    fav: false,
    folderNameOf: (m) => (m.folder == null ? undefined : byId.get(m.folder)?.name),
  });
  syncSections();
  refreshChecks();
}

/** 폴더 화면: 제목은 폴더 이름, 부제는 상위 경로, 안에는 하위 폴더 → 문서 순. */
export function renderFolder(data: HomeData, folderId: string): void {
  lastDocs = data.docs;
  lastFolders = data.folders;
  pruneDeadlines(data.docs.map((d) => d.id));
  cancelSelect();
  const folder = folderById(data.folders).get(folderId);
  if (!folder) { hooks?.enterFolder(null); return; }
  $('home-scroll').hidden = true;
  ($('btn-open') as HTMLElement).hidden = false; // 여기서 연 문서는 이 폴더에 들어간다
  const view = $('folder-view');
  view.hidden = false;
  startThumbBackfill(data.docs);
  $('folder-name').textContent = folder.name;
  $('folder-sub').textContent = parentPathLabel(data.folders, folder, t("맨 위"));
  (view.querySelector('.sort-name') as HTMLElement).textContent = `${t("정렬")}: ${sortLabel(folderSort())}`;
  const kids = childrenOf(data.folders).get(folderId) ?? [];
  const docs = sortDocs(docsIn(data.docs, data.folders, folderId), folderSort());
  ($('folder-sub-sec') as HTMLElement).hidden = kids.length === 0;
  renderFolderRows($('folder-sub-list'), kids, countsOf(data.docs, data.folders));
  renderDocRows($('folder-doc-list'), docs, { fav: false });
  ($('folder-docs-empty') as HTMLElement).hidden = kids.length + docs.length > 0;
  refreshChecks();
}

/** 화면을 떠날 때 뒷채우기를 멈춘다. main의 show()·열기 길에서 부른다. */
export function noteHomeHidden(): void {
  stopThumbBackfill();
}

/** 빈 칸 머리글을 접고 빈 문서 안내를 맞춘다. 행을 접었다 펼칠 때마다 부른다. */
export function syncSections(): void {
  const visible = (ul: HTMLElement | null) => !!ul && !!ul.querySelector('li:not(.gone)');
  const favList = $('fav-list');
  const folderList = $('folder-list');
  const recents = $('recents');
  if (!$('home-scroll').hidden) {
    ($('fav-label') as HTMLElement).hidden = !visible(favList);
    favList.hidden = !visible(favList);
    ($('folder-label') as HTMLElement).hidden = !visible(folderList);
    folderList.hidden = !visible(folderList);
    ($('recents-empty') as HTMLElement).hidden = visible(favList) || visible(folderList) || visible(recents);
  } else {
    ($('folder-docs-empty') as HTMLElement).hidden =
      visible($('folder-sub-list')) || visible($('folder-doc-list'));
    ($('folder-sub-sec') as HTMLElement).hidden = !visible($('folder-sub-list'));
  }
}

// ── 정렬 시트 ────────────────────────────────────────────────

function openSortSheet(current: DocSort, onPick: (s: DocSort) => void): void {
  const h = hooks;
  if (!h) return;
  h.actions.openSheet(
    `<h2>${t("정렬")}</h2>
     <div class="group dw-menu">
       ${SORTS.map((s) => `<button class="row" data-sort="${s}"><span class="grow"><span class="t">${sortLabel(s)}</span></span><span class="tick" ${s === current ? '' : 'hidden'}>${CHECK}</span></button>`).join('')}
     </div>`,
    (root) => {
      for (const s of SORTS) {
        root.querySelector(`[data-sort="${s}"]`)!.addEventListener('click', () => {
          h.actions.closeSheet();
          if (s !== current) onPick(s);
        });
      }
    },
  );
}

// ── 폴더 이름 시트(만들기·이름 바꾸기) ───────────────────────

export function openNewFolderSheet(parent: string | null): void {
  const siblings = (childrenOf(lastFolders).get(parent ?? '') ?? []).map((f) => f.name);
  openFolderNameSheet({
    title: t("새 폴더"),
    submit: t("만들기"),
    initial: '',
    siblings,
    onSubmit: async (name) => {
      try {
        await createFolder(name, parent);
        hooks?.reload();
        return null;
      } catch (e) {
        const k = storeErrKind(e);
        if (k === 'name_taken') return k;
        hooks?.actions.toast(t("폴더를 만들지 못했어요"));
        console.error('dw create folder failed', e);
        return 'close' as const;
      }
    },
  });
}

export function openRenameSheet(folder: Folder): void {
  const siblings = (childrenOf(lastFolders).get(folder.parent ?? '') ?? [])
    .filter((f) => f.id !== folder.id).map((f) => f.name);
  openFolderNameSheet({
    title: t("이름 바꾸기"),
    submit: t("저장"),
    initial: folder.name,
    siblings,
    onSubmit: async (name) => {
      if (name === folder.name) return 'close' as const;
      try {
        await renameFolder(folder.id, name);
        hooks?.reload();
        return null;
      } catch (e) {
        const k = storeErrKind(e);
        if (k === 'name_taken') return k;
        hooks?.actions.toast(t("이름을 바꾸지 못했어요"));
        console.error('dw rename folder failed', e);
        return 'close' as const;
      }
    },
  });
}

type NameSubmit = (name: string) => Promise<null | 'close' | 'name_taken'>;

function openFolderNameSheet(opts: { title: string; submit: string; initial: string; siblings: string[]; onSubmit: NameSubmit }): void {
  const h = hooks;
  if (!h) return;
  h.actions.openSheet(
    `<h2>${opts.title}</h2>
     <div class="group"><div class="box mi-field">
       <label for="dw-folder-name">${t("폴더 이름")}</label>
       <input id="dw-folder-name" maxlength="60" autocomplete="off" value="" />
     </div></div>
     <p class="foot name-err" hidden></p>
     <button type="button" class="mi-save" data-act="ok">${opts.submit}</button>
     <button type="button" class="mi-clear" data-act="cancel">${t("취소")}</button>`,
    (root) => {
      const input = root.querySelector<HTMLInputElement>('#dw-folder-name')!;
      const err = root.querySelector<HTMLElement>('.name-err')!;
      input.value = opts.initial;
      const fail = (msg: string) => { err.textContent = msg; err.hidden = false; input.focus(); };
      const submit = async () => {
        err.hidden = true;
        const v = validateFolderName(input.value, opts.siblings);
        if (v === 'name_empty') return fail(t("이름을 넣어 주세요"));
        if (v === 'name_too_long') return fail(t("이름은 40자까지예요"));
        if (v === 'name_taken') return fail(t("같은 이름의 폴더가 있어요"));
        const name = input.value.trim();
        const r = await opts.onSubmit(name);
        if (r === 'name_taken') return fail(t("같은 이름의 폴더가 있어요"));
        h.actions.closeSheet();
      };
      root.querySelector('[data-act="ok"]')!.addEventListener('click', () => void submit());
      root.querySelector('[data-act="cancel"]')!.addEventListener('click', () => h.actions.closeSheet());
      input.addEventListener('keydown', (e) => { if (e.key === 'Enter') void submit(); });
      setTimeout(() => { input.focus(); input.select(); }, 50);
    },
  );
}

// ── 폴더 꾹 메뉴 ─────────────────────────────────────────────

export function openFolderMenuSheet(folder: Folder): void {
  const h = hooks;
  if (!h) return;
  const count = countInSubtree(lastDocs, lastFolders, folder.id);
  h.actions.openSheet(
    `<div class="dw-menu-head">
       <span class="folder-ic big" aria-hidden="true">${folderIcon()}</span>
       <span class="grow"><span class="mh-name"></span><span class="mh-sub"></span></span>
     </div>
     <div class="group dw-menu">
       <button class="row" data-act="rename"><span class="grow"><span class="t">${t("이름 바꾸기")}</span></span></button>
       <button class="row" data-act="move"><span class="grow"><span class="t">${t("옮기기")}</span></span></button>
       <button class="row danger" data-act="remove"><span class="grow"><span class="t">${t("지우기")}</span></span></button>
     </div>`,
    (root) => {
      root.querySelector('.mh-name')!.textContent = folder.name;
      root.querySelector('.mh-sub')!.textContent = count > 0 ? t("문서 {n}개", { n: count }) : t("비어 있어요");
      root.querySelector('[data-act="rename"]')!.addEventListener('click', () => openRenameSheet(folder));
      root.querySelector('[data-act="move"]')!.addEventListener('click', () => {
        h.actions.closeSheet();
        openMoveSheet([], [folder]);
      });
      root.querySelector('[data-act="remove"]')!.addEventListener('click', () => {
        h.actions.closeSheet();
        void deleteFolderFlow(folder);
      });
    },
  );
}

const folderIcon = () =>
  '<svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/></svg>';

// ── 옮기기 시트 ──────────────────────────────────────────────

export function openMoveSheet(metas: DocItem[], folders: Folder[]): void {
  const h = hooks;
  if (!h || (!metas.length && !folders.length)) return;
  const n = metas.length + folders.length;
  const byId = folderById(lastFolders);
  const docPrev = new Map(metas.map((m) => [m.id, docFolderOf(m, lastFolders)]));
  const folderPrev = new Map(folders.map((f) => [f.id, f.parent]));
  const off = moveDisabledTargets(
    lastFolders,
    metas.map((m) => ({ folder: docPrev.get(m.id) ?? null })),
    folders.map((f) => ({ id: f.id, parent: f.parent })),
  );
  const kids = childrenOf(lastFolders);
  // 시트 안에서 만든 폴더 이름(토스트에 쓴다. 목록을 새로 읽기 전이라 byId에 없다).
  let madeName: string | null = null;
  // 접힘 상태: 지금 있는 곳의 조상은 펼쳐 둔다.
  const open = new Set<string>(['']);
  for (const f of folders) for (const p of parentChainIds(lastFolders, f.id)) open.add(p);
  for (const m of metas) {
    const pf = docPrev.get(m.id);
    if (pf) for (const p of parentChainIds(lastFolders, pf)) open.add(p);
  }

  // 흐리게 둘 뿐 단추는 살려 둔다. 펼침 단추는 흐린 행에서도 눌려야 해서 disabled를 쓰지 않는다.
  const rowHtml = (id: string | null, name: string, depth: number, disabled: boolean, hasKids: boolean, isOpen: boolean): string => `
    <button type="button" class="mv-row${disabled ? ' off' : ''}" data-target="${id ?? ''}" ${disabled ? 'aria-disabled="true"' : ''}>
      <span class="mv-indent" style="width:${depth * 20}px"></span>
      ${hasKids ? `<span class="mv-fold" data-fold="${id ?? ''}" aria-hidden="true">${foldIcon(isOpen)}</span>` : '<span class="mv-fold"></span>'}
      <span class="mv-name">${name}</span>
    </button>`;

  const paint = (root: HTMLElement) => {
    const box = root.querySelector('.mv-tree')!;
    const parts: string[] = [];
    const walk = (parent: string | null, depth: number) => {
      for (const f of kids.get(parent ?? '') ?? []) {
        parts.push(rowHtml(f.id, escapeHtml(f.name), depth, off.has(f.id), (kids.get(f.id) ?? []).length > 0, open.has(f.id)));
        if (open.has(f.id)) walk(f.id, depth + 1);
      }
    };
    walk(null, 0);
    parts.unshift(rowHtml(null, t("맨 위"), 0, off.has(null), (kids.get('') ?? []).length > 0, open.has('')));
    box.innerHTML = parts.join('');
  };

  h.actions.openSheet(
    `<h2>${t("옮길 폴더 고르기")}</h2>
     <button type="button" class="row mv-new" data-act="new">${PLUS}<span>${t("새 폴더")}</span></button>
     <div class="group"><div class="mv-tree"></div></div>`,
    (root) => {
      paint(root);
      root.querySelector('.mv-tree')!.addEventListener('click', (e) => {
        const fold = (e.target as HTMLElement).closest('[data-fold]') as HTMLElement | null;
        if (fold) {
          e.stopPropagation();
          const id = fold.dataset.fold!;
          if (open.has(id)) open.delete(id);
          else open.add(id);
          paint(root);
          return;
        }
        const btn = (e.target as HTMLElement).closest('[data-target]') as HTMLElement | null;
        if (!btn || btn.classList.contains('off')) return; // 흐린 곳(지금 곳·자기·하위)은 고르지 못한다
        const target = btn.dataset.target! || null;
        void doMove(target);
      });
      root.querySelector('[data-act="new"]')!.addEventListener('click', () => {
        // 시트 안에서 만들고 바로 그리로 옮긴다. 부모는 지금 보고 있는 폴더.
        const parent = h.currentFolder();
        const siblings = (childrenOf(lastFolders).get(parent ?? '') ?? []).map((f) => f.name);
        openFolderNameSheet({
          title: t("새 폴더"),
          submit: t("만들기"),
          initial: '',
          siblings,
          onSubmit: async (name) => {
            try {
              const made = await createFolder(name, parent);
              madeName = made.name;
              // 이름 시트가 닫히기 전에 목록을 새로그린다(이름 시트가 닫히면 옮기기가 끝난다).
              const data = await loadHomeData();
              lastDocs = data.docs;
              lastFolders = data.folders;
              await doMove(made.id);
              return null;
            } catch (err) {
              const k = storeErrKind(err);
              if (k === 'name_taken') return k;
              h.actions.toast(t("폴더를 만들지 못했어요"));
              console.error('dw create folder in move failed', err);
              return 'close' as const;
            }
          },
        });
      });
    },
  );

  async function doMove(target: string | null): Promise<void> {
    const hh = hooks;
    if (!hh) return;
    const docIds = metas.map((m) => m.id);
    const folderIds = folders.map((f) => f.id);
    try {
      if (docIds.length) await moveDocs(docIds, target);
      if (folderIds.length) await moveFolders(folderIds, target);
    } catch (e) {
      const k = storeErrKind(e);
      hh.actions.toast(k === 'cycle' ? t("그 폴더 안으로는 옮길 수 없어요") : t("옮기지 못했어요"));
      console.error('dw move failed', e);
      return;
    }
    hh.actions.closeSheet();
    const targetName = target == null ? t("맨 위") : (madeName ?? byId.get(target)?.name ?? t("맨 위"));
    madeName = null;
    cancelSelect();
    hh.reload();
    showUndoToast(
      t("{n}개를 ‘{name}’로 옮겼어요", { n, name: targetName }),
      () => {
        // 되돌리기: 문서·폴더를 이전 자리로. 같은 이전 자리끼리 묶어 부른다.
        const backDocs = new Map<string | null, string[]>();
        for (const m of metas) {
          const p = docPrev.get(m.id) ?? null;
          const list = backDocs.get(p) ?? [];
          list.push(m.id);
          backDocs.set(p, list);
        }
        const backFolders = new Map<string | null, string[]>();
        for (const f of folders) {
          const p = folderPrev.get(f.id) ?? null;
          const list = backFolders.get(p) ?? [];
          list.push(f.id);
          backFolders.set(p, list);
        }
        void (async () => {
          try {
            for (const [p, ids] of backDocs) await moveDocs(ids, p);
            for (const [p, ids] of backFolders) await moveFolders(ids, p);
          } catch (e) { hh.actions.toast(t("옮기지 못했어요")); console.error('dw move undo failed', e); }
          hh.reload();
        })();
      },
      () => {},
    );
  }
}

function parentChainIds(folders: Folder[], id: string): string[] {
  const byId = folderById(folders);
  const out: string[] = [];
  let cur = byId.get(id);
  const seen = new Set<string>();
  while (cur?.parent != null && !seen.has(cur.id)) {
    seen.add(cur.id);
    out.push(cur.parent);
    cur = byId.get(cur.parent);
  }
  return out;
}

const foldIcon = (isOpen: boolean) =>
  `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" style="transform:rotate(${isOpen ? 90 : 0}deg)"><path d="M9 6l6 6-6 6"/></svg>`;

const escapeHtml = (s: string): string => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

// ── 고르기 막대 동작 ─────────────────────────────────────────

function selectedDocs(): DocItem[] {
  const byId = new Map(lastDocs.map((d) => [d.id, d]));
  return [...selDocs].map((id) => byId.get(id)).filter((d): d is DocItem => !!d);
}
function selectedFolders(): Folder[] {
  const byId = folderById(lastFolders);
  return [...selFolders].map((id) => byId.get(id)).filter((f): f is Folder => !!f);
}

function moveSelection(): void {
  const h = hooks;
  if (!h) return;
  const docs = selectedDocs();
  const folders = selectedFolders();
  if (!docs.length && !folders.length) return;
  openMoveSheet(docs, folders);
}

async function favSelection(): Promise<void> {
  const h = hooks;
  if (!h) return;
  const docs = selectedDocs();
  if (!docs.length) return;
  const on = docs.some((d) => !d.favorite);
  try {
    for (const d of docs) {
      if (!!d.favorite !== on) {
        await setFavorite(d.id, on);
        d.favorite = on;
      }
    }
  } catch (e) { h.actions.toast(t("즐겨찾기를 바꾸지 못했어요")); console.error('dw select fav failed', e); }
  h.reload();
}

async function deleteSelection(): Promise<void> {
  const h = hooks;
  if (!h) return;
  // 문서가 든 폴더는 두 갈래 시트로 하나씩 먼저 치운 뒤, 나머지는 한 번에 묶어 지운다.
  // 시트 흐름이 끝날 때까지(되돌리기 만료·취소) 기다렸다가, 실제로 지웠을 때만 나머지로
  // 이어간다. 시트 선택 직후 바로 잇던 예전 길은 시트가 거듭 뜨고 같은 폴더를 두 번
  // 지워(두 번째는 not_found 실패) 지운 행을 되살리곤 했다(D7).
  const withDocs = selectedFolders().find((f) => countInSubtree(lastDocs, lastFolders, f.id) > 0 || (childrenOf(lastFolders).get(f.id) ?? []).length > 0);
  if (withDocs) {
    if (await deleteFolderFlow(withDocs)) await deleteSelection();
    return;
  }
  const docs = selectedDocs();
  const folders = selectedFolders();
  if (!docs.length && !folders.length) return;
  const keys = [...docs.map((d) => `doc:${d.id}`), ...folders.map((f) => `folder:${f.id}`)];
  const n = docs.length + folders.length;
  setRowsGone(keys, true);
  // 알림이 떠 있는 동안 같은 문서를 또 지우지 못하게 고르기를 바로 끝낸다.
  cancelSelect();
  syncSections();
  showUndoToast(
    t("{n}개를 지웠어요", { n }),
    () => {
      setRowsGone(keys, false);
      syncSections();
    },
    async () => {
      try {
        for (const d of docs) await deleteDoc(d.id);
        for (const f of folders) await deleteFolder(f.id, false);
        h.reload();
      } catch (e) {
        h.actions.toast(t("지우지 못했어요"));
        console.error('dw select delete failed', e);
        setRowsGone(keys, false);
        syncSections();
      }
    },
  );
}

// ── 폴더 지우기(두 갈래) ─────────────────────────────────────
// 비어 있으면 묻지 않고 지우고 되돌리기 알림. 문서가 있으면 시트:
// [폴더만 지우기(안의 문서는 위로)]·[문서까지 지우기]·[취소].
// 문서까지 지우기는 문서 지우기처럼 알림이 닫힐 때 실제로 지운다.

/**
 * 폴더 지우기 흐름. 폴더를 실제로 지웠으면 true, 취소·되돌리기·실패면 false를 돌려준다.
 * [문서까지 지우기]는 되돌리기 만료(실제 삭제·다시 그리기)까지 기다렸다가 끝난다.
 * 고르기 막대의 묶음 지우기가 시트가 거듭 뜨거나(선택이 살아 있어 재귀가 바로 이어지던 결함 D7)
 * 같은 폴더를 두 번 지우며(두 번째는 not_found) 지운 행을 되살리는 일을 막는다.
 */
export function deleteFolderFlow(folder: Folder): Promise<boolean> {
  const h = hooks;
  if (!h) return Promise.resolve(false);
  const sub = childrenOf(lastFolders).get(folder.id) ?? [];
  const n = countInSubtree(lastDocs, lastFolders, folder.id);
  const goneKeys = (f: Folder): string[] => {
    const ids = new Set<string>();
    const walk = (id: string) => {
      ids.add(`folder:${id}`);
      for (const c of childrenOf(lastFolders).get(id) ?? []) walk(c.id);
    };
    walk(f.id);
    for (const d of lastDocs) {
      const df = docFolderOf(d, lastFolders);
      if (df && ids.has(`folder:${df}`)) ids.add(`doc:${d.id}`);
    }
    return [...ids];
  };
  if (n === 0 && sub.length === 0) {
    const key = `folder:${folder.id}`;
    selFolders.delete(folder.id);
    setRowsGone([key], true);
    syncSections();
    return new Promise<boolean>((resolve) => {
      showUndoToast(
        t("‘{name}’ 폴더를 지웠어요", { name: folder.name }),
        () => {
          setRowsGone([key], false);
          syncSections();
          resolve(false);
        },
        async () => {
          try {
            await deleteFolder(folder.id, false);
            h.reload();
            resolve(true);
          } catch (e) {
            h.actions.toast(t("폴더를 지우지 못했어요"));
            console.error('dw delete folder failed', e);
            setRowsGone([key], false);
            syncSections();
            resolve(false);
          }
        },
      );
    });
  }
  return new Promise<boolean>((resolve) => {
    h.actions.openSheet(
      `<h2>${t("‘{name}’ 폴더를 지울까요?", { name: folder.name })}</h2>
       <div class="group dw-menu">
         <button class="row emph" data-act="up"><span class="grow"><span class="t">${t("폴더만 지우기")}</span><span class="s">${t("안의 문서는 위로 올라와요")}</span></span></button>
         <button class="row danger" data-act="all"><span class="grow"><span class="t">${t("문서까지 지우기")}</span><span class="s">${t("안의 문서와 하위 폴더까지 모두 지워요")}</span></span></button>
       </div>
       <button type="button" class="mi-clear" data-act="cancel">${t("취소")}</button>`,
      (root) => {
        root.querySelector('[data-act="up"]')!.addEventListener('click', () => {
          h.actions.closeSheet();
          void (async () => {
            let done = false;
            try {
              await deleteFolder(folder.id, false);
              done = true;
            } catch (e) {
              h.actions.toast(t("폴더를 지우지 못했어요"));
              console.error('dw delete folder up failed', e);
            }
            cancelSelect();
            h.reload();
            resolve(done);
          })();
        });
        root.querySelector('[data-act="all"]')!.addEventListener('click', () => {
          h.actions.closeSheet();
          const keys = goneKeys(folder);
          setRowsGone(keys, true);
          syncSections();
          showUndoToast(
            t("‘{name}’ 폴더를 지웠어요", { name: folder.name }),
            () => {
              setRowsGone(keys, false);
              syncSections();
              resolve(false);
            },
            async () => {
              try {
                await deleteFolder(folder.id, true);
                for (const d of lastDocs) {
                  const df = docFolderOf(d, lastFolders);
                  if (df && keys.includes(`folder:${df}`)) h.actions.onRemoved(d.id);
                }
                cancelSelect();
                h.reload();
                resolve(true);
              } catch (e) {
                h.actions.toast(t("폴더를 지우지 못했어요"));
                console.error('dw delete folder all failed', e);
                setRowsGone(keys, false);
                syncSections();
                resolve(false);
              }
            },
          );
        });
        root.querySelector('[data-act="cancel"]')!.addEventListener('click', () => {
          h.actions.closeSheet();
          resolve(false);
        });
      },
    );
  });
}

