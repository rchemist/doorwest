// 홈·폴더 목록 행: 밀어서 지우기, 꾹 눌러 메뉴, 즐겨찾기, 썸네일, 고르기(체크), 폴더 행.
// 행 만들기는 이 파일이 맡고, 칸(즐겨찾기·폴더·최근)·폴더 화면·시트 틀은 folders-ui.ts가 맡는다.
// main.ts는 이 파일의 행과 folders-ui의 화면을 HomeActions 하나로 잇는다.
import { deleteDoc, kindOf, setFavorite, subLine } from './docs.ts';
import type { DocMeta } from './docs.ts';
import type { DocItem, Folder } from './folder-model.ts';
import { onThumbReady, thumbUrl } from './thumbs.ts';
import { t, tc } from './i18n.ts';
import { homeDeadlineLabel } from './deadline-store.ts';

/** main.ts가 채워 주는 화면 연결. 목록 모듈은 문서를 여는 법만 몰라도 되게 뒷문을 넘겨 받는다. */
export type HomeActions = {
  openDoc(meta: DocMeta): void;
  openDocAndEdit(meta: DocMeta): void;
  shareDoc(meta: DocMeta): void;
  printDoc(meta: DocMeta): void;
  /** 지우기가 실제로 끝난(되돌리기 만료) 뒤. main.ts가 열린 문서 자리를 비운다. */
  onRemoved(id: string): void;
  /** 목록을 다시 읽어 그린다(즐겨찾기 바꾸기 등 뒤에). */
  refresh(): void;
  /** 행을 접었다 펼친 뒤 칸 머리글을 맞춘다(빈 칸 접기 등). folders-ui가 넣는다. */
  syncSections(): void;
  toast(msg: string): void;
  openSheet(html: string, wire: (root: HTMLElement) => void): void;
  closeSheet(): void;
  /** 폴더 화면으로 들어간다. */
  openFolder(folder: Folder): void;
  /** 문서 꾹 메뉴의 [폴더로 옮기기], 고르기 막대의 [옮기기]가 여는 시트. folders-ui가 넣는다. */
  openMove(metas: DocItem[], folders: Folder[]): void;
  /** 폴더 꾹 메뉴·고르기의 폴더 지우기. folders-ui가 넣는다. */
  openFolderMenu(folder: Folder): void;
  /** 고르기 중인지. 고르는 중에는 행을 누르면 여는 대신 체크한다. */
  selecting(): boolean;
  selected(kind: 'doc' | 'folder', id: string): boolean;
  toggleSelect(kind: 'doc' | 'folder', id: string): void;
};

const SWIPE_W = 96; // 밀어서 나오는 지우기 칸 폭
const OPEN_MIN = 36; // 이만큼만 밀어도 놓으면 열린 채 둔다
const LONG_PRESS_MS = 500;
const UNDO_MS = 4000;
const SLOP = 8; // 밀기·스크롤을 가르기 전까지는 무시하는 손가락 흔들림

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const q = <T extends HTMLElement>(sel: string) => document.querySelector(sel) as T;

// 행과 시트에 쓰는 22px(지우기 칸은 20px) 선 아이콘. 두꺼운 선은 앱의 다른 아이콘과 맞췄다.
const icon = (paths: string, size = 22, sw = 1.6) =>
  `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${sw}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg>`;
const STAR_PATH = 'M12 3.3l2.6 5.4 5.9.8-4.3 4.1 1.1 5.8L12 16.6l-5.3 2.8 1.1-5.8L3.5 9.5l5.9-.8z';
const starIcon = (filled: boolean, size = 22, sw = 1.6) =>
  `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="${filled ? 'currentColor' : 'none'}" stroke="currentColor" stroke-width="${sw}" stroke-linejoin="round" aria-hidden="true"><path d="${STAR_PATH}"/></svg>`;
const ICONS = {
  eye: icon('<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12Z"/><circle cx="12" cy="12" r="3"/>'),
  pencil: icon('<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="M13.5 6.5l4 4"/>', 22, 1.7),
  send: icon('<path d="M12 15V3"/><path d="M7.5 7.5 12 3l4.5 4.5"/><path d="M5 12v6a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-6"/>', 22, 1.7),
  print: icon('<path d="M6 9V3h12v6"/><path d="M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2"/><rect x="6" y="14" width="12" height="7" rx="1"/>'),
  trash: icon('<path d="M3 6h18"/><path d="M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6"/><path d="M14 11v6"/>'),
  folder: icon('<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>'),
  move: icon('<path d="M12 3v10"/><path d="M7.5 7.5 12 3l4.5 4.5"/><path d="M4 13v6a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-6"/>', 22, 1.7),
  check: icon('<path d="M5 12.5l4.5 4.5L19 7.5"/>', 18, 2),
  rename: icon('<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="M13.5 6.5l4 4"/>', 22, 1.7),
};

// ── 되돌리기 알림(한 번에 하나) ──────────────────────────────
// 새로 띄우면 앞의 일을 먼저 마무리한다(빨리 둘을 지우면 앞 지우기가 바로 끝난다).
type PendingUndo = { timer: number; undo: () => void; commit: () => void };
let pending: PendingUndo | null = null;

function hideUndoToast(): void {
  $('undo-toast').hidden = true;
}

function settlePending(runCommit: boolean): void {
  const p = pending;
  pending = null;
  if (!p) return;
  clearTimeout(p.timer);
  hideUndoToast();
  if (runCommit) p.commit();
}

/** 되돌리기 알림을 띄운다. 만료되면 commit(실제 지우기·적용), 단추를 누르면 undo(되돌리기). */
export function showUndoToast(msg: string, undo: () => void, commit: () => void | Promise<void>): void {
  settlePending(true);
  q('#undo-toast .undo-msg').textContent = msg;
  $('undo-toast').hidden = false;
  const timer = window.setTimeout(() => {
    if (!pending || pending.timer !== timer) return;
    pending = null;
    hideUndoToast();
    void commit();
  }, UNDO_MS);
  pending = { timer, undo, commit: () => { clearTimeout(timer); void commit(); } };
}

/** 화면을 떠날 때 미룬 일을 버린다(지우기는 이미 끝난 것으로 본다). */
export function cancelUndoToast(): void {
  settlePending(false);
}

// ── 목록 그리기 ──────────────────────────────────────────────

/** 열려 있던(밀린) 행. 한 번에 하나만 연다. */
let openLi: HTMLElement | null = null;
/** 행 키("doc:id"·"folder:id") → 행. 시트의 지우기가 행을 바로 치울 때 찾는 데 쓴다. */
const rows = new Map<string, HTMLElement>();
export const rowKey = (kind: 'doc' | 'folder', id: string): string => `${kind}:${id}`;
/** 마지막으로 목록을 그릴 때의 연결. 되돌리기 단추가 쓴다. */
let act: HomeActions | null = null;

const rowOf = (kind: 'doc' | 'folder', id: string): HTMLElement | null => rows.get(rowKey(kind, id)) ?? null;

/** 바깥(folders-ui)에서 행을 접었다 펼친다. 되돌리기·지우기 흐름이 쓴다. */
export function setRowsGone(keys: string[], gone: boolean): void {
  for (const k of keys) rows.get(k)?.classList.toggle('gone', gone);
}

export type DocRowOpts = {
  fav: boolean;
  /** 홈 최근처럼 폴더에 든 문서에도 폴더 이름을 덧붙일 때(문서별 이름). */
  folderNameOf?: (meta: DocItem) => string | undefined;
};

/** 문서 행 여러 개를 ul에 그린다. 썸네일·체크·밀기·꾹 누르기를 잇는다. */
export function renderDocRows(list: HTMLElement, metas: DocItem[], opts: DocRowOpts): void {
  wireOnce();
  const items = metas.map((m) => buildDocRow(m, opts));
  list.replaceChildren(...items);
  for (const li of items) rows.set(rowKey('doc', li.dataset.id!), li);
  refreshChecks();
}

/** 폴더 행 여러 개를 ul에 그린다. counts는 폴더 id → 하위 문서 수. */
export function renderFolderRows(list: HTMLElement, folders: Folder[], counts: Map<string, number>): void {
  wireOnce();
  const items = folders.map((f) => buildFolderRow(f, counts.get(f.id) ?? 0));
  list.replaceChildren(...items);
  for (const li of items) rows.set(rowKey('folder', li.dataset.id!), li);
  refreshChecks();
}

/** 고르기 막대에서 체크가 바뀌면 행의 체크를 맞춘다. */
export function refreshChecks(): void {
  if (!act) return;
  const on = act.selecting();
  for (const [key, li] of rows) {
    const sep = key.indexOf(':');
    li.classList.toggle('selecting', on);
    li.classList.toggle('checked', on && act.selected(key.slice(0, sep) as 'doc' | 'folder', key.slice(sep + 1)));
  }
}

function buildDocRow(meta: DocItem, opts: DocRowOpts): HTMLElement {
  const li = document.createElement('li');
  li.dataset.id = meta.id;
  li.dataset.kind = 'doc';
  // VoiceOver(Q5): 행을 단추로 알려 주고 Enter·Space로도 연다(아래 wireRow의 keydown).
  li.setAttribute('role', 'button');
  li.tabIndex = 0;
  // 아래 깔린 지우기 칸: 앞면이 왼쪽으로 밀리면 오른쪽에서 나온다.
  const del = document.createElement('button');
  del.type = 'button';
  del.className = 'swipe-del';
  del.setAttribute('aria-label', tc("문서 목록", "지우기"));
  del.innerHTML = `${ICONS.trash}<span>${tc("문서 목록", "지우기")}</span>`;
  // 지우기 칸의 누름은 이 단추가 직접 먹는다(행의 클릭은 .swipe-del을 건너뛴다).
  del.addEventListener('click', () => removeRow(li, meta));
  li.appendChild(del);
  // 앞면: 체크·그림·이름·부제(즐겨찾기 행은 별). 밀기는 이 면을 밀어 옮긴다.
  const front = document.createElement('div');
  front.className = 'swipe-front';
  front.innerHTML = '<span class="sel-check" aria-hidden="true"></span><span class="thumb"><img alt=""><span class="kind"></span></span><span class="meta"><span class="name"></span><span class="sub"></span></span>';
  front.querySelector('.sel-check')!.innerHTML = ICONS.check;
  if (opts.fav) {
    const s = document.createElement('span');
    s.className = 'fav-star';
    s.setAttribute('aria-label', t("즐겨찾기"));
    s.setAttribute('role', 'img'); // 표시(상태)라 글로 읽게 한다(Q5)
    s.innerHTML = starIcon(true, 18, 1.4);
    front.appendChild(s);
  }
  li.appendChild(front);
  // VoiceOver·키보드용 지우기 길(Q5): 평소엔 보이지 않지만 접근성 나무에는 있고, 초점이 오면
  // 행 안 오른쪽에 나타난다. 밀어서 지우기와 같은 removeRow을 부르므로 실행 취소 알림도 같다.
  const rowDel = document.createElement('button');
  rowDel.type = 'button';
  rowDel.className = 'row-del';
  rowDel.textContent = tc("문서 목록", "지우기");
  rowDel.addEventListener('click', () => removeRow(li, meta));
  li.appendChild(rowDel);
  li.querySelector('.thumb .kind')!.textContent = kindOf(meta.name);
  li.querySelector('.name')!.textContent = meta.name;
  const dl = homeDeadlineLabel(meta.id); // 찾은 제출 기한: 지난 날짜는 붙이지 않는다
  const folderName = opts.folderNameOf?.(meta);
  const folderBit = folderName ? ` · ${folderName}` : '';
  li.querySelector('.sub')!.textContent = `${subLine(meta, Date.now())}${folderBit}${dl ? ` · ${dl}` : ''}`;
  observeThumb(li.querySelector('.thumb img') as HTMLImageElement, meta);
  wireDocRow(li, meta);
  return li;
}

function buildFolderRow(folder: Folder, count: number): HTMLElement {
  const li = document.createElement('li');
  li.dataset.id = folder.id;
  li.dataset.kind = 'folder';
  li.setAttribute('role', 'button');
  li.tabIndex = 0;
  const front = document.createElement('div');
  front.className = 'swipe-front folder-front';
  front.innerHTML = '<span class="sel-check" aria-hidden="true"></span><span class="folder-ic" aria-hidden="true"></span><span class="meta"><span class="name"></span><span class="sub"></span></span>';
  front.querySelector('.sel-check')!.innerHTML = ICONS.check;
  front.querySelector('.folder-ic')!.innerHTML = ICONS.folder;
  li.appendChild(front);
  li.querySelector('.name')!.textContent = folder.name;
  li.querySelector('.sub')!.textContent = count > 0 ? t("문서 {n}개", { n: count }) : t("비어 있어요");
  wireFolderRow(li, folder);
  return li;
}

// ── 썸네일: 보이는 행만 읽는다 ──────────────────────────────

const thumbMetas = new Map<string, DocItem>();
let thumbObs: IntersectionObserver | null = null;

function thumbObserver(): IntersectionObserver {
  if (!thumbObs) {
    thumbObs = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (!e.isIntersecting) continue;
          const img = e.target as HTMLImageElement;
          thumbObs?.unobserve(img);
          const meta = thumbMetas.get(img.dataset.docId!);
          if (!meta) continue;
          void thumbUrl(meta).then((url) => {
            if (!url) return;
            img.src = url;
            img.closest('.thumb')?.querySelector('.kind')?.setAttribute('hidden', '');
          });
        }
      },
      { rootMargin: '120px' },
    );
  }
  return thumbObs;
}

function observeThumb(img: HTMLImageElement, meta: DocItem): void {
  // 썸네일이 아직 없는 행도 등록한다: 뒷채우기가 끝나면 applyReadyThumb이 이 행을 찾는다.
  thumbMetas.set(meta.id, meta);
  img.dataset.docId = meta.id;
  if (meta.thumb) thumbObserver().observe(img);
}

/** 뒷채우기로 그림이 생기면 그 행의 그림을 바꾼다(W3의 onThumbReady). */
function applyReadyThumb(id: string, stamp: number): void {
  const meta = thumbMetas.get(id);
  const imgs = document.querySelectorAll<HTMLImageElement>(`img[data-doc-id="${CSS.escape(id)}"]`);
  if (!meta || imgs.length === 0) return;
  meta.thumb = stamp; // 새 그림: 빈 thumb이면 thumbUrl이 null, 같은 값이면 옛 캐시를 준다
  void thumbUrl(meta).then((url) => {
    if (!url) return;
    for (const img of imgs) {
      thumbObs?.unobserve(img);
      img.src = url;
      img.closest('.thumb')?.querySelector('.kind')?.setAttribute('hidden', '');
    }
  });
}

// ── 행 조작: 밀기 · 꾹 누르기 ────────────────────────────────

function openRow(li: HTMLElement): void {
  if (openLi !== li) closeOpenRow();
  openLi = li;
  li.querySelector<HTMLElement>('.swipe-del')!.style.width = ''; // 길게 밀며 넓어진 칸을 96px로 되돌린다
  li.classList.add('open'); // 지우기 칸은 이때만 보인다(visibility)
  li.querySelector<HTMLElement>('.swipe-front')!.style.transform = `translateX(${-SWIPE_W}px)`;
}

function closeOpenRow(): void {
  if (!openLi) return;
  openLi.classList.remove('open');
  openLi.querySelector<HTMLElement>('.swipe-front')!.style.transform = '';
  openLi.querySelector<HTMLElement>('.swipe-del')?.style.setProperty('width', '');
  openLi = null;
}

/** 행 하나에 밀기와 꾹 누르기를 맡긴다. 세로로 기운 손가락은 목록 스크롤에 그냥 맡긴다. */
function wireDocRow(li: HTMLElement, meta: DocItem): void {
  let sx = 0;
  let sy = 0;
  let startOff = 0; // 손가락을 대기 전 이미 열린 행은 96px부터 다시 민다
  let off = 0; // 마지막으로 밀린 폭
  let mode: 'tap' | 'h' | 'v' = 'tap';
  let timer: number | null = null;
  let longPressed = false;
  let dragged = false; // 밀던 손가락이 떨어진 자리의 클릭은 버린다

  const stopTimer = () => { if (timer !== null) { clearTimeout(timer); timer = null; } };
  const front = () => li.querySelector<HTMLElement>('.swipe-front')!;
  // 96px까지는 지우기 칸만 드러나고, 그 너머로도 손가락을 따라간다. 행 폭의 60%를 넘겨 놓아야
  // "끝까지 밀기"로 보고 지운다(조금 길게 민 것만으로 지워지지 않게).
  const fullW = () => li.clientWidth * 0.6;
  const dragTo = (w: number) => {
    off = Math.min(Math.max(w, 0), li.clientWidth);
    li.classList.add('dragging');
    front().style.transform = off > 0 ? `translateX(${-off}px)` : '';
    // 96px 너머로 밀면 지우기 칸도 함께 넓어져 빈틈이 보이지 않는다.
    li.querySelector<HTMLElement>('.swipe-del')!.style.width = off > SWIPE_W ? `${off}px` : '';
  };
  const settle = (allowCommit: boolean) => {
    stopTimer();
    li.classList.remove('pressing', 'dragging');
    if (mode === 'h') {
      if (allowCommit && off >= Math.max(fullW(), SWIPE_W * 2)) { removeRow(li, meta); return; }
      if (off >= OPEN_MIN) { openRow(li); return; }
      if (openLi === li) { closeOpenRow(); return; }
      // 닫혀 있던 행을 조금만 밀다 놓은 경우: 이 행을 제자리로 돌린다.
      front().style.transform = '';
      li.querySelector<HTMLElement>('.swipe-del')!.style.width = '';
    }
  };

  li.addEventListener('contextmenu', (e) => e.preventDefault()); // 꾹 누름의 기본 메뉴를 막는다
  li.addEventListener('pointerdown', (e) => {
    if (act?.selecting()) return; // 고르는 중에는 누름=체크, 밀기·메뉴는 쉰다
    if (openLi && openLi !== li) closeOpenRow(); // 다른 행을 만지면 열린 행부터 닫는다
    mode = 'tap';
    longPressed = false;
    dragged = false;
    sx = e.clientX;
    sy = e.clientY;
    startOff = openLi === li ? SWIPE_W : 0;
    off = startOff;
    li.classList.add('pressing');
    // 지우기 칸을 꾹 누르는 것은 메뉴로 이어지지 않게 한다. 그 칸의 일은 지우기 하나뿐이다.
    if ((e.target as HTMLElement).closest('.swipe-del')) return;
    timer = window.setTimeout(() => {
      timer = null;
      longPressed = true;
      li.classList.remove('pressing');
      window.getSelection()?.removeAllRanges(); // 손가락이 아직 붙어 있어 생긴 선택을 지운다(iOS)
      openDocMenuSheet(meta);
    }, LONG_PRESS_MS);
  });
  li.addEventListener('pointermove', (e) => {
    if (act?.selecting()) return;
    const dx = sx - e.clientX;
    const dy = sy - e.clientY;
    if (mode === 'tap' && Math.hypot(dx, dy) < SLOP) return;
    if (mode === 'tap') mode = Math.abs(dx) > Math.abs(dy) ? 'h' : 'v';
    if (mode === 'v') { stopTimer(); li.classList.remove('pressing'); return; }
    stopTimer();
    li.classList.remove('pressing');
    dragged = true;
    dragTo(startOff + dx);
  });
  li.addEventListener('pointerup', () => settle(true));
  li.addEventListener('pointercancel', () => settle(false));
  li.addEventListener('pointerleave', () => settle(false));
  li.addEventListener('click', (e) => {
    if ((e.target as HTMLElement).closest('.swipe-del, .row-del')) return; // 지우기 칸의 클릭은 그 단추가 먹는다
    if (act?.selecting()) { act.toggleSelect('doc', meta.id); return; }
    if (openLi === li) { closeOpenRow(); return; } // 열린 행의 내용을 누르면 열기보다 닫기를 택한다
    if (longPressed || dragged) { longPressed = false; dragged = false; return; }
    act?.openDoc(meta);
  });
  // VoiceOver(Q5): 행 단추를 Enter·Space로도 연다.
  li.addEventListener('keydown', (e) => {
    if (e.target !== li) return; // 안의 지우기 단추는 제각각
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (act?.selecting()) act.toggleSelect('doc', meta.id);
      else act?.openDoc(meta);
    }
  });
}

function wireFolderRow(li: HTMLElement, folder: Folder): void {
  let timer: number | null = null;
  let longPressed = false;
  const stopTimer = () => { if (timer !== null) { clearTimeout(timer); timer = null; } };
  li.addEventListener('contextmenu', (e) => e.preventDefault());
  li.addEventListener('pointerdown', () => {
    if (act?.selecting()) return;
    longPressed = false;
    li.classList.add('pressing');
    timer = window.setTimeout(() => {
      timer = null;
      longPressed = true;
      li.classList.remove('pressing');
      window.getSelection()?.removeAllRanges();
      act?.openFolderMenu(folder);
    }, LONG_PRESS_MS);
  });
  li.addEventListener('pointerup', stopTimer);
  li.addEventListener('pointercancel', () => { stopTimer(); li.classList.remove('pressing'); });
  li.addEventListener('pointerleave', () => { stopTimer(); li.classList.remove('pressing'); });
  li.addEventListener('click', () => {
    li.classList.remove('pressing');
    if (act?.selecting()) { act.toggleSelect('folder', folder.id); return; }
    if (longPressed) { longPressed = false; return; }
    act?.openFolder(folder);
  });
  li.addEventListener('keydown', (e) => {
    if (e.target !== li) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (act?.selecting()) act.toggleSelect('folder', folder.id);
      else act?.openFolder(folder);
    }
  });
}

// ── 지우기와 되돌리기(문서 한 개) ────────────────────────────

/** 행을 바로 치우고, 실제 지우기는 되돌리기 알림 만료(4초)까지 미룬다. */
function removeRow(li: HTMLElement, meta: DocItem): void {
  if (openLi === li) openLi = null;
  // 밀려 있던 상태로 치운다. 되돌릴 때 닫힌 행으로 돌아오게 하려는 것이다.
  li.classList.remove('open');
  li.querySelector<HTMLElement>('.swipe-front')!.style.transform = '';
  li.classList.add('gone');
  act?.syncSections();
  showUndoToast(
    t("‘{name}’를 지웠어요", { name: meta.name }),
    () => {
      li.classList.remove('gone');
      act?.syncSections();
    },
    async () => {
      try {
        await deleteDoc(meta.id);
        act?.onRemoved(meta.id);
        // 되돌리기 만료로 실제 삭제됐으니 행을 DOM에서 뺀다(D-AND-2: .gone 채로 남지 않게).
        rows.delete(rowKey('doc', meta.id));
        li.remove();
      } catch (e) {
        act?.toast(t("지우지 못했어요"));
        console.error('dw-home delete failed', e);
        li.classList.remove('gone');
        act?.syncSections();
      }
    },
  );
}

// ── 꾹 누른 메뉴 시트 ────────────────────────────────────────

function openDocMenuSheet(meta: DocItem): void {
  closeOpenRow();
  act?.openSheet(
    `<div class="dw-menu-head">
       <span class="thumb small"><span class="kind"></span></span>
       <span class="grow"><span class="mh-name"></span><span class="mh-sub"></span></span>
     </div>
     <div class="group dw-menu">
       <button class="row" data-act="open">${ICONS.eye}<span class="grow"><span class="t">${t("보기")}</span></span></button>
       <button class="row" data-act="edit">${ICONS.pencil}<span class="grow"><span class="t">${t("고치기")}</span></span></button>
       <button class="row" data-act="send">${ICONS.send}<span class="grow"><span class="t">${t("보내기")}</span></span></button>
       <button class="row" data-act="print">${ICONS.print}<span class="grow"><span class="t">${t("인쇄")}</span></span></button>
     </div>
     <div class="group dw-menu">
       <button class="row" data-act="move">${ICONS.move}<span class="grow"><span class="t">${t("폴더로 옮기기")}</span></span></button>
       <button class="row" data-act="fav"><span class="ric hot fav-ic"></span><span class="grow"><span class="t fav-t"></span></span></button>
       <button class="row danger" data-act="remove"><span class="ric hot">${ICONS.trash}</span><span class="grow"><span class="t">${t("목록에서 지우기")}</span><span class="s">${t("이 앱이 둔 사본만 지워요. 원본은 그대로예요.")}</span></span></button>
     </div>`,
    (root) => {
      root.querySelector('.dw-menu-head .kind')!.textContent = kindOf(meta.name);
      root.querySelector('.mh-name')!.textContent = meta.name;
      root.querySelector('.mh-sub')!.textContent = subLine(meta, Date.now());
      const favIc = root.querySelector<HTMLElement>('.fav-ic')!;
      const favT = root.querySelector<HTMLElement>('.fav-t')!;
      favIc.innerHTML = starIcon(!!meta.favorite);
      favT.textContent = meta.favorite ? t("즐겨찾기에서 빼기") : t("즐겨찾기에 넣기");
      root.querySelector('[data-act="open"]')!.addEventListener('click', () => { act!.closeSheet(); act!.openDoc(meta); });
      root.querySelector('[data-act="edit"]')!.addEventListener('click', () => { act!.closeSheet(); act!.openDocAndEdit(meta); });
      root.querySelector('[data-act="send"]')!.addEventListener('click', () => { act!.closeSheet(); act!.shareDoc(meta); });
      root.querySelector('[data-act="print"]')!.addEventListener('click', () => { act!.closeSheet(); act!.printDoc(meta); });
      root.querySelector('[data-act="move"]')!.addEventListener('click', () => { act!.closeSheet(); act!.openMove([meta], []); });
      root.querySelector('[data-act="fav"]')!.addEventListener('click', async () => {
        const on = !meta.favorite;
        try {
          await setFavorite(meta.id, on);
          meta.favorite = on;
          act!.closeSheet();
          act!.refresh();
        } catch (e) { act!.toast(t("즐겨찾기를 바꾸지 못했어요")); console.error('dw-home favorite failed', e); }
      });
      root.querySelector('[data-act="remove"]')!.addEventListener('click', () => {
        act!.closeSheet();
        const li = rowOf('doc', meta.id);
        if (li) removeRow(li, meta); else act!.refresh();
      });
    },
  );
}

// ── 문서 화면의 별 단추 ──────────────────────────────────────

/** 문서 화면 상단의 별을 문서의 즐겨찾기 상태에 맞춘다. */
export function refreshFavButton(btn: HTMLButtonElement, meta: DocMeta | null): void {
  btn.hidden = !meta;
  if (!meta) return;
  const fav = !!meta.favorite; // 예전 메타에는 favorite가 없다(없으면 아니요).
  btn.innerHTML = starIcon(fav);
  btn.style.color = fav ? 'var(--accent)' : 'var(--ink2)';
  btn.setAttribute('aria-label', fav ? t("즐겨찾기에서 빼기") : t("즐겨찾기에 넣기"));
}

/** 문서 화면의 별 단추를 잇는다. 누르면 meta.json의 favorite를 바꾼다. */
export function wireFavButton(btn: HTMLButtonElement, getMeta: () => DocMeta | null, onError: (msg: string) => void): void {
  btn.addEventListener('click', async () => {
    const meta = getMeta();
    if (!meta) return;
    const on = !meta.favorite;
    try {
      await setFavorite(meta.id, on);
      meta.favorite = on;
      refreshFavButton(btn, meta);
    } catch (e) { onError(t("즐겨찾기를 바꾸지 못했어요")); console.error('dw-home favorite failed', e); }
  });
}

// ── 한 번만 이는 전역 연결 ───────────────────────────────────
let wired = false;
/** 열린 행 밖을 누르거나 목록을 굴리면 열린 행을 닫고, 되돌리기 단추를 잇는다. */
export function wireOnce(): void {
  if (wired) return;
  wired = true;
  onThumbReady(applyReadyThumb);
  document.addEventListener('pointerdown', (e) => {
    if (openLi && !openLi.contains(e.target as Node)) closeOpenRow();
  }, true);
  document.querySelector('#home-scroll')?.addEventListener('scroll', closeOpenRow, { passive: true });
  document.querySelector('#folder-scroll')?.addEventListener('scroll', closeOpenRow, { passive: true });
  q('#undo-toast .undo-btn').addEventListener('click', () => {
    const p = pending;
    pending = null;
    if (!p) return;
    clearTimeout(p.timer);
    hideUndoToast();
    p.undo();
  });
}

/** 행 그리기를 시작할 때 연결을 넘긴다(고르기 체크를 맞추는 데 쓴다). */
export function setHomeActions(a: HomeActions): void {
  act = a;
}
