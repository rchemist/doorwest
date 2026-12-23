// Office(DOCX·XLSX·PPTX) 보기·고치기의 배선. 형식별 모듈(office-docx·office-xlsx·office-pptx)을
// 그 형식 문서를 열 때만 동적 import()로 불러온다. 진행 카드·토스트는 main.ts 것을 넘겨받고,
// 찾기(find.ts)·인쇄(print.ts)는 이 모듈의 도우미를 거쳐 형식별 모듈에 닿는다.
// 고치기: 형식 모듈이 edit(OfficeEdit)를 주면 '고치기'를 보인다. 누른 자리(hit)에 HWP·PDF와 같은 입력 칸을
// 띄우고, 확정하면 setText. 되돌리기는 이 모듈의 {id, before, after} 대열이고, 저장은 edit.save()의 원래 형식 바이트다.
import { invoke } from '@tauri-apps/api/core';
import { t } from './i18n.ts';
import { elementToThumbSource, thumbAfterFirstPage } from './thumbs.ts';
import type { OfficeDoc, OfficeSpot, OfficeUi } from './office-types';
import { hideFillChips, showFillChips } from './myinfo';
import { type OutMode, printElements } from './print';
import { getScale, onScaleChange, resetZoom } from './zoom';

export type OoxmlKind = 'DOCX' | 'XLSX' | 'PPTX';
/** 구형(OLE) 형식. XLS는 SheetJS가 읽어 XLSX 표 화면으로, DOC·PPT는 글자만 뽑아 "글자만 보기"로 연다. */
export type LegacyKind = 'DOC' | 'XLS' | 'PPT';
export type OfficeKind = OoxmlKind | LegacyKind;
export const isOffice = (kind: string): kind is OfficeKind =>
  kind === 'DOCX' || kind === 'XLSX' || kind === 'PPTX' || kind === 'DOC' || kind === 'XLS' || kind === 'PPT';
export const isLegacy = (kind: string): kind is LegacyKind => kind === 'DOC' || kind === 'XLS' || kind === 'PPT';
/** 서식을 읽지 않고 글자만 보여 주는 형식(PDF로 보내도 글자만 담긴다). */
export const isTextOnly = (kind: string) => kind === 'DOC' || kind === 'PPT';

// main.ts의 진행 카드·토스트(모듈 순환을 피하려고 열 때 넘겨받는다).
export type OfficeHostUi = {
  showLoading(name: string, size?: number): void;
  loadStep(n: number, barTo: number, barMs: number, pages?: number): Promise<void>;
  toast(msg: string): void;
  /** 고치기로 글자가 바뀐 뒤(찾기 결과를 다시 얹는다). */
  changed?(): void;
};

type Rect = { x: number; y: number; w: number; h: number };
type OfficeModule = { open(root: HTMLElement, bytes: Uint8Array, ui: OfficeUi): Promise<OfficeDoc> };

// 형식별 모듈은 동적 import()로 나뉜다. glob이라 아직 없는 형식 모듈(예: PPTX)이 있어도 빌드가 깨지지 않는다.
const MODULES = import.meta.glob<OfficeModule>(['./office-docx.ts', './office-xlsx.ts', './office-pptx.ts', './office-legacy.ts']);
/** 이 빌드에 들어 있는 Office 형식(모듈이 있는 것만). */
export const officeKinds = () => (['DOCX', 'XLSX', 'PPTX'] as const).filter((k) => MODULES[`./office-${k.toLowerCase()}.ts`]);
// 형식 → 불러올 모듈 파일. XLS는 XLSX 모듈이, DOC·PPT는 글자만 보기 모듈이 맡는다.
const MODULE_OF: Record<OfficeKind, string> = {
  DOCX: './office-docx.ts', XLSX: './office-xlsx.ts', PPTX: './office-pptx.ts',
  XLS: './office-xlsx.ts', DOC: './office-legacy.ts', PPT: './office-legacy.ts',
};
/** 형식 모듈을 불러온다(번들에 든 glob 경로로). 이 빌드에 없으면 null. 썸네일 뒷채우기도 이것을 쓴다. */
export const loadOfficeModule = (k: OfficeKind): Promise<OfficeModule> | null => MODULES[MODULE_OF[k]]?.() ?? null;

const pagesEl = document.getElementById('pages') as HTMLElement;
const statusEl = document.getElementById('doc-status') as HTMLElement;

let doc: OfficeDoc | null = null;
let kind: OfficeKind | null = null;
let seq = 0; // 여는 도중 다른 문서로 바뀌었는지 가리는 표식
let host: OfficeHostUi | null = null;

const mark = (label: string) => {
  console.log(`S0 ${label} js+${Math.round(performance.now())}ms`);
  invoke('mark', { label }).catch(() => {});
};
const fmtSize = (n: number) => (n >= 1 << 20 ? `${(n / (1 << 20)).toFixed(1)}MB` : `${Math.max(1, Math.round(n / 1024))}KB`);

// 화면 배율은 zoom.ts가 단일 출처다(폭 맞춤 × 확대 배수). 형식 모듈은 열 때 쪽 상자를 zoom.ts에 등록하고
// (setSurface), 배율이 바뀌면 relayout()으로 쪽 안쪽(DOCX 축소 배율·XLSX 표 배율·PPTX 캔버스)을 맞춘다.
export const officeScale = () => getScale();
export const officeIsOpen = () => !!doc;
/** 읽기 모드를 지원하는 열린 Office 문서면 그 소스, 아니면 null. */
export const officeCanRead = () => !!doc?.read;
export const officeReadSource = (makeUrl: (mime: string, data: Uint8Array) => string) => doc?.read?.(makeUrl) ?? null;
const pageEls = () => (doc ? Array.from(pagesEl.querySelectorAll<HTMLDivElement>(':scope > .page')) : []);
/** 찾기 하이라이트를 얹을 쪽 상자(find.ts의 views 모양). */
export const officeViews = () => pageEls().map((el) => ({ el }));

/** 첫 쪽 그림(썸네일용). DOM 쪽을 굳힌다. 아직 없으면 null. */
export const officeFirstPageSource = (): Promise<HTMLCanvasElement | null> => {
  const el = pageEls()[0];
  return el ? elementToThumbSource(el) : Promise.resolve(null);
};

// 해석 시간 예상(1KB당 ms, 기준은 개발 Mac 측정의 약 4배). 진행 막대가 목표에 먼저 닿아 멈춰 보이지 않게 넉넉히 잡는다.
const PARSE_MS_PER_KB: Record<OfficeKind, number> = { DOCX: 2.5, XLSX: 2, PPTX: 3, DOC: 1.5, XLS: 3, PPT: 1.5 };

function setStatus() {
  if (!doc || !kind) return;
  const n = doc.pages;
  const state = editing ? t("고치는 중") : dirty ? t("고친 내용 있음") : t("읽기 전용");
  const size = kind === 'XLSX' || kind === 'XLS' ? t("시트 {n}개", { n }) : kind === 'PPTX' ? t("{n}장", { n }) : t("{n}쪽", { n });
  statusEl.textContent = `${state} · ${kind} · ${isTextOnly(kind) ? t("글자만 보기 · {size}", { size }) : size}`;
}

/** Office 문서를 연다. 열었으면 true. 실패하면 화면을 비우고 알린다. */
export async function openOffice(name: string, bytes: Uint8Array, ui: OfficeHostUi): Promise<boolean> {
  closeOffice();
  const ext = name.toLowerCase().replace(/^.*\./, '');
  const k = (['docx', 'xlsx', 'pptx', 'doc', 'xls', 'ppt'].includes(ext) ? ext.toUpperCase() : 'PPTX') as OfficeKind;
  const my = ++seq;
  resetZoom(); // 새 문서는 폭 맞춤부터
  if (!document.getElementById('load-bar')) ui.showLoading(name, bytes.length);
  const sizeEl = document.querySelector('.lc-size');
  if (sizeEl) sizeEl.textContent = fmtSize(bytes.length);
  await ui.loadStep(1, 0.25, 600);
  const kb = Math.max(1, bytes.length / 1024);
  const t0 = performance.now();
  let opened: OfficeDoc;
  try {
    // 형식별 코드는 이때 처음 내려받는다(번들 분리).
    const load = MODULES[MODULE_OF[k]];
    if (!load) { showUnsupported(name); return false; }
    const mod = await load();
    if (my !== seq) return false;
    await ui.loadStep(2, 0.72, Math.min(12000, 700 + kb * PARSE_MS_PER_KB[k]));
    const moduleUi: OfficeUi = { loadStep: ui.loadStep, toast: ui.toast, cssScale: officeScale };
    opened = await mod.open(pagesEl, bytes, moduleUi);
  } catch (e) {
    if (my !== seq) return false;
    console.error('S0 office open failed', e);
    if (isLegacy(k)) { showLegacyFail(name, k, e); return false; }
    statusEl.textContent = t("열 수 없는 문서");
    pagesEl.replaceChildren();
    ui.toast(t("이 문서는 열 수 없어요"));
    return false;
  }
  if (my !== seq) { opened.close(); return false; }
  doc = opened;
  kind = k;
  host = ui;
  const t1 = performance.now();
  mark('office_first_page');
  console.log(`S0 office kind=${k} open+page0=${Math.round(t1 - t0)}ms pages=${doc.pages} bytes=${bytes.length}`);
  setStatus();
  document.getElementById('capsule')!.hidden = false;
  void thumbAfterFirstPage(officeFirstPageSource); // 썸네일: 한가할 때 첫 쪽을 저장
  return true;
}

/** 지금 연 Office 문서를 내려 놓는다(DOM·object URL·캔버스). 다른 문서를 열 때마다 부른다. */
export function closeOffice() {
  seq++;
  if (!doc) return;
  try { doc.close(); } catch (e) { console.error('S0 office close', e); }
  doc = null;
  kind = null;
  host = null;
  editing = false;
  firstEdit = true;
  dirty = false;
  undoStack = [];
  redoStack = [];
  notifyUndo();
  delete pagesEl.dataset.scale;
  pagesEl.classList.remove('office-docx', 'office-xlsx', 'office-pptx', 'office-legacy');
}

// 확대·축소·화면 돌림: zoom.ts가 쪽 상자 크기를 바꾼 뒤 부른다. 쪽 안쪽을 새 배율에 맞춘다.
onScaleChange(() => { doc?.relayout(); });

/** 찾기: 형식별 search 결과(배율 1의 쪽 px). find.ts가 화면 배율(getScale)을 곱해 놓는다. */
export function officeSearch(q: string): { page: number; rects: Rect[] }[] {
  if (!doc || !q) return [];
  return doc.search(q);
}

/**
 * 찾기 결과로 옮겨 갈 때 그 쪽이 보이게 한다. 숨은 쪽(XLSX의 다른 시트)이면 형식 모듈에
 * 'office-reveal' 사건으로 알려 펼치게 하고, 쪽 상자가 가로로 스크롤되면 히트를 가운데로 옮긴다.
 */
export function officeReveal(page: number, rect?: Rect) {
  const el = pageEls()[page];
  if (!el) return;
  if (el.hidden || el.offsetParent === null) pagesEl.dispatchEvent(new CustomEvent('office-reveal', { detail: page }));
  if (rect && el.scrollWidth > el.clientWidth) {
    el.scrollLeft = Math.max(0, rect.x + rect.w / 2 - el.clientWidth / 2);
  }
}

/** 인쇄: 형식 모듈이 만든 인쇄용 쪽을 print.ts의 웹뷰 인쇄 경로로 보낸다. */
// post가 있으면 인쇄 쪽을 만든 뒤 고친다(보내기 전 점검의 가리기). false를 돌려주면 보내지 않고 던진다.
export async function printOffice(name: string, anchor?: DOMRect, mode: OutMode = 'print', post?: (pages: HTMLElement[]) => boolean): Promise<boolean> {
  if (!doc || !kind) throw new Error(t("문서가 없어요"));
  return printElements(name, kind, async () => {
    const pages = await doc!.printPages();
    if (post && !post(pages)) throw new Error(t("가리지 못했어요"));
    return pages;
  }, anchor, mode);
}

/** 지금 연 Office 문서의 인쇄용 쪽(보내기 전 점검이 글자를 훑을 때 쓴다). */
export async function officePrintPages(): Promise<HTMLElement[]> {
  return doc ? doc.printPages() : [];
}

/**
 * 구형 문서를 못 열었을 때: 열기 실패 대신 이유와 다음 길을 적은 안내를 보인다(막다른 길 금지 — 위쪽 막대로 홈에 돌아간다).
 * 암호가 걸린 문서는 그 말을, 그 밖에는 "모양 그대로는 아직 못 연다"는 안내를 준다.
 */
export function showLegacyFail(name: string, kind: LegacyKind, e: unknown) {
  closeOffice();
  const reason = (e as { reason?: string } | null)?.reason ?? (/password|encrypt/i.test(String((e as Error | null)?.message)) ? 'encrypted' : 'broken');
  statusEl.textContent = t("열 수 없는 문서");
  const head = reason === 'encrypted' ? t("암호가 걸린 문서예요") : t("이 형식은 아직 모양 그대로 못 열어요");
  const body = reason === 'encrypted'
    ? t("암호를 푼 파일을 PDF나 DOCX로 저장해 다시 보내 주세요.")
    : t("PDF나 DOCX로 저장해 다시 보내 주세요.<br>보낸 사람에게 부탁하거나, 컴퓨터에서 \"다른 이름으로 저장\"하면 돼요.");
  pagesEl.innerHTML = `<div class="office-unsupported" role="status">
      <div class="ou-badge"></div>
      <h2></h2>
      <p>${body}</p>
    </div>`;
  pagesEl.querySelector('.ou-badge')!.textContent = kind;
  pagesEl.querySelector('h2')!.textContent = head;
  document.getElementById('capsule')!.hidden = true;
  console.log(`S0 legacy open failed name=${name.length}ch reason=${reason}`);
}

/** 모르는 형식: 엔진에 넘기지 않고 조용히 알린다. */
export function showUnsupported(name: string) {
  closeOffice();
  const dot = name.lastIndexOf('.');
  const ext = dot > 0 ? name.slice(dot + 1).toUpperCase() : '';
  statusEl.textContent = t("열 수 없는 형식");
  pagesEl.innerHTML = `<div class="office-unsupported" role="status">
      <div class="ou-badge"></div>
      <h2></h2>
      <p>${t("도어웨스트는 {list} 문서를 열 수 있어요. DOC·PPT는 글자만 보여 드려요.<br>다른 형식은 차례로 늘려 갈게요.", { list: ['HWP', 'HWPX', 'PDF', ...officeKinds(), 'XLS'].join(' · ') })}</p>
    </div>`;
  pagesEl.querySelector('h2')!.textContent = t("이 형식은 아직 열 수 없어요");
  pagesEl.querySelector('.ou-badge')!.textContent = ext || '?';
  document.getElementById('capsule')!.hidden = true;
}

// ── 고치기 ──────────────────────────────────────────────────
type Step = { id: string; before: string; after: string }[];
let editing = false;
let dirty = false;
let undoStack: Step[] = [];
let redoStack: Step[] = [];
let editSeq = 0; // 고칠 때마다 올라가는 번호(저장 중에 들어온 고침을 가리는 데 쓴다)
let firstEdit = true; // 문서마다 첫 고치기의 시간을 남긴다(측정)
const undoListeners = new Set<() => void>();
const notifyUndo = () => undoListeners.forEach((f) => f());
const findRe = (q: string) => new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'gi');

/** 지금 연 Office 문서를 고칠 수 있는지(형식 모듈이 edit를 줬는지). */
export const officeCanEdit = () => !!doc?.edit;
export const officeDirty = () => dirty;
export const officeCanUndo = () => undoStack.length > 0;
export const officeCanRedo = () => redoStack.length > 0;
export function onOfficeUndoStateChange(fn: () => void) { undoListeners.add(fn); }

/** main.ts의 고치기 켜고 끄기를 따라 상태 줄을 맞춘다. 끄면 열린 입력 칸은 blur로 먼저 확정된다. */
export function officeSetEditing(on: boolean) {
  editing = on;
  setStatus();
}

// 바뀐 자리들을 문서에 넣는다(되돌리기는 before, 다시 하기는 after).
function apply(step: Step, dir: 'before' | 'after') {
  const ed = doc?.edit;
  if (!ed) return;
  const list = dir === 'before' ? [...step].reverse() : step;
  for (const s of list) (dir === 'before' && ed.undoText ? ed.undoText : ed.setText).call(ed, s.id, s[dir]);
}

function record(step: Step) {
  if (!step.length) return;
  undoStack.push(step);
  redoStack = [];
  editSeq++;
  dirty = true;
  setStatus();
  notifyUndo();
}

export function officeUndo() {
  const step = undoStack.pop();
  if (!step) return;
  apply(step, 'before');
  redoStack.push(step);
  editSeq++;
  dirty = true;
  setStatus();
  notifyUndo();
  host?.changed?.();
}

export function officeRedo() {
  const step = redoStack.pop();
  if (!step) return;
  apply(step, 'after');
  undoStack.push(step);
  editSeq++;
  dirty = true;
  setStatus();
  notifyUndo();
  host?.changed?.();
}

/** 고치는 중 쪽을 누름: 그 자리(hit)에 입력 칸을 띄운다. */
export function officeTap(e: MouseEvent) {
  const ed = doc?.edit;
  const target = e.target as HTMLElement;
  if (!ed || target.closest('.cell-input')) return;
  const pageEl = target.closest<HTMLElement>('.page');
  if (!pageEl) return;
  const page = Number(pageEl.dataset.page);
  const r = pageEl.getBoundingClientRect();
  const s = getScale();
  // 쪽 상자가 가로·세로로 스크롤되면(XLSX 표) 스크롤만큼 더한다.
  const x = (e.clientX - r.left + pageEl.scrollLeft) / s;
  const y = (e.clientY - r.top + pageEl.scrollTop) / s;
  const t0 = performance.now();
  const spot = ed.hit(page, x, y);
  if (!spot) { host?.toast(t("글자 칸이나 문단을 눌러 고쳐요")); return; }
  openSpotInput(pageEl, spot, t0);
}

// HWP·PDF와 같은 입력 칸(.cell-input)을 자리 위에 띄운다. Enter·포커스 해제로 확정, Esc는 그만둔다.
function openSpotInput(pageEl: HTMLElement, spot: OfficeSpot, t0: number) {
  const multi = !!spot.multiline;
  const input = document.createElement(multi ? 'textarea' : 'input');
  input.className = multi ? 'cell-input office-input multi' : 'cell-input office-input';
  const place = () => {
    const s = getScale();
    const { x, y, w, h } = spot.rect;
    input.style.left = `${x * s}px`;
    input.style.top = `${y * s}px`;
    input.style.width = `${Math.max(w * s, 120)}px`;
    input.style.height = `${Math.max(h * s, multi ? 72 : 36)}px`;
    // 글자 크기는 자리 높이를 따르되 읽을 만하게(iOS가 확대하지 않는 16px 이상) 둔다.
    input.style.fontSize = `${Math.round(Math.max(16, Math.min(22, (multi ? 18 : h * 0.6) * s)))}px`;
  };
  place();
  const offScale = onScaleChange(place); // 확대·돌림에도 자리 위에 붙어 있게
  input.value = spot.text;
  input.placeholder = t("칸에 넣을 글자");
  pageEl.appendChild(input);
  input.focus();
  input.setSelectionRange(input.value.length, input.value.length);
  showFillChips(input as HTMLInputElement, spot.hint ?? null);
  console.log(`S0 office tap kind=${kind} ms=${Math.round(performance.now() - t0)}`);
  let done = false;
  const finish = (keep: boolean) => {
    if (done) return;
    done = true;
    offScale();
    const after = input.value;
    input.remove();
    hideFillChips();
    const ed = doc?.edit;
    if (!keep || !ed || after === spot.text) return;
    const t = performance.now();
    ed.setText(spot.id, after);
    const ms = Math.round(performance.now() - t);
    if (firstEdit) { firstEdit = false; mark('office_first_edit'); }
    console.log(`S0 office edit kind=${kind} ms=${ms} tap_to_commit=${Math.round(performance.now() - t0)}`);
    record([{ id: spot.id, before: spot.text, after }]);
    host?.changed?.();
  };
  input.addEventListener('keydown', (e) => {
    const k = e as KeyboardEvent;
    if (k.isComposing) return; // 한글 조합 중 Enter는 무시한다.
    if (k.key === 'Enter' && !(multi && k.shiftKey)) { k.preventDefault(); finish(true); }
    else if (k.key === 'Escape') finish(false);
  });
  input.addEventListener('blur', () => finish(true));
}

// 찾기 결과 사각형(배율 1)의 가운데에 있는 자리.
const spotAt = (page: number, r: Rect) => doc?.edit?.hit(page, r.x + r.w / 2, r.y + r.h / 2) ?? null;

/** 바꾸기(지금 결과 하나): 같은 자리 안에서 몇 번째 결과인지 세어 그것만 바꾼다. */
export function officeReplaceOne(hits: { page: number; rect: Rect }[], index: number, q: string, r: string): boolean {
  const ed = doc?.edit;
  const h = hits[index];
  if (!ed || !h || !q) return false;
  const spot = spotAt(h.page, h.rect);
  if (!spot) return false;
  let nth = 0;
  for (let j = 0; j < index; j++) if (hits[j].page === h.page && spotAt(hits[j].page, hits[j].rect)?.id === spot.id) nth++;
  let k = -1;
  const after = spot.text.replace(findRe(q), (m) => (++k === nth ? r : m));
  if (k < nth || after === spot.text) return false;
  ed.setText(spot.id, after);
  record([{ id: spot.id, before: spot.text, after }]);
  return true;
}

/** 모두 바꾸기. 되돌리기를 위해 바뀔 자리의 원래 글자를 먼저 모은다(찾기 결과의 자리). */
export function officeReplaceAll(q: string, r: string): number {
  const ed = doc?.edit;
  if (!ed || !q) return 0;
  const spots = new Map<string, { page: number; rect: Rect; before: string }>();
  for (const h of doc!.search(q)) {
    const rect = h.rects[0];
    if (!rect) continue;
    const sp = spotAt(h.page, rect);
    if (sp && !spots.has(sp.id)) spots.set(sp.id, { page: h.page, rect, before: sp.text });
  }
  const n = ed.replaceAll(q, r);
  const step: Step = [];
  for (const [id, s] of spots) {
    const now = spotAt(s.page, s.rect);
    const after = now && now.id === id ? now.text : s.before.replace(findRe(q), () => r);
    if (after !== s.before) step.push({ id, before: s.before, after });
  }
  record(step);
  if (n && !step.length) { editSeq++; dirty = true; setStatus(); }
  return n;
}

/** 원래 형식으로 저장: 형식 모듈의 바이트를 persist(작업 사본 쓰기)로 넘긴다. 바뀐 것이 없으면 null. */
export async function officeSave(persist: (bytes: Uint8Array) => Promise<string>): Promise<string | null> {
  const ed = doc?.edit;
  if (!ed || !dirty) return null;
  const t = performance.now();
  const seq = editSeq;
  const bytes = await ed.save();
  const path = await persist(bytes);
  console.log(`S0 office save kind=${kind} ms=${Math.round(performance.now() - t)} bytes=${bytes.length}`);
  if (seq === editSeq) dirty = false; // 저장하는 동안 새로 고친 것이 있으면 아직 고친 내용 있음
  setStatus();
  return path;
}
