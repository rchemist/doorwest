// PDF 고치기: 양식 칸(AcroForm) 채우기와 서명·글상자 놓기. 화면에서는 값을 메모리에만 들고 있다가,
// 완료를 누르면 pdf-write.ts(pdf-lib)로 원본 PDF에 기록하고 작업 사본에 저장한 뒤 다시 연다.
// 칸 위치는 PDF.js page.getAnnotations()의 위젯 사각형을 쓴다. 쪽 그림(canvas) 위에 덮개를 얹는다.
import { clearSpots, spotsInPieces, type Spot } from './sign-spots';
import type { PDFPageProxy } from 'pdfjs-dist';
import { getDocument } from 'pdfjs-dist';
import type { RedactBox } from './pdf-redact';
import { pdfHooks, pdfPassword, pdfState, reloadPdf, setPdfStatus } from './pdf';
import { hideFillChips, pickFieldHint, showFillChips } from './myinfo';
import { signMime, type SignImage } from './sign';
import type { FieldEdit, FormFontKind, SignPlacement, TextPlacement } from './pdf-write';
import type { PdfFieldInfo } from './fill-match';
import krFontUrl from './fonts/NotoSansKR-Form.woff?url';
import jpFontUrl from './fonts/NotoSansJP-Form.woff?url';
import scFontUrl from './fonts/NotoSansSC-Form.woff?url';
import tcFontUrl from './fonts/NotoSansTC-Form.woff?url';
import { noteSuccess } from './review';
import { getLocale, t } from './i18n';
import { getScale, onScaleChange } from './zoom';
import { freeSpot, type Rect } from './pdf-free-spot';
import './pdf-text.css';

type Kind = 'text' | 'check' | 'radio';
// rect는 배율 1 화면 좌표(pt, 쪽 회전 반영) [왼쪽, 위, 폭, 높이]. hint는 칩 순서를 정하는 힌트 글자(없으면 null).
// alt·left·above는 한 번에 채우기가 쓰는 라벨 후보(보조 이름·왼쪽 라벨·위쪽 제목/역할 글).
type Field = {
  name: string; kind: Kind; page: number; rect: number[]; on?: string; maxLen?: number;
  hint: string | null; alt: string | null; left: string | null; above: string | null; el: HTMLElement;
};
type Placed = { page: number; x: number; y: number; w: number; h: number; sign: SignImage; el: HTMLElement; url: string };
// 글상자: 쪽 위에 놓인 자유 글자. x·y는 글자 상자의 왼쪽 위(배율 1 화면 좌표), size는 pt.
// 폭은 내용에 따라 정해지므로(요소에 폭을 정하지 않는다) 들고 다니지 않는다.
type TextBox = { page: number; x: number; y: number; size: number; text: string; el: HTMLElement };
// 가린 상자: 배율 1 화면 좌표(pt). 저장 때 그 쪽을 그림으로 굳히며 검게 칠한다(pdf-redact.ts).
type RedactRect = { page: number; x: number; y: number; w: number; h: number; el: HTMLElement };
type Ui = { toast: (msg: string) => void };
// 위젯 필드 중 쓰는 것만(PDF.js 주석 자료의 일부).
type Widget = {
  subtype: string; fieldType?: string; fieldName?: string; fieldValue?: unknown; rect: number[];
  readOnly?: boolean; hidden?: boolean; checkBox?: boolean; radioButton?: boolean; pushButton?: boolean;
  exportValue?: string; buttonValue?: string; maxLen?: number; alternativeText?: string;
};
// 쪽 글자 조각 중 라벨 찾기에 필요한 것만(화면 좌표, 배율 1). y는 바닥선, h는 글자 높이.
type Piece = { str: string; left: number; right: number; y: number; h: number };

const pagesEl = document.getElementById('pages') as HTMLElement;
const SIGN_W_PT = (30 / 25.4) * 72; // 30mm
const SIGN_MAX_H_PT = 3 * 72; // 세로로 지나치게 긴 서명은 3인치로 제한

let active = false;
let ui: Ui = { toast: () => {} };
let fields: Field[] = [];
const initial = new Map<string, string | boolean>();
const values = new Map<string, string | boolean>();
let placed: Placed[] = [];
let texts: TextBox[] = []; // 놓인 글상자
let redacts: RedactRect[] = []; // 가린 상자
let pending: SignImage | null = null;
// 고치기 도구. main.ts의 도구 막대가 setPdfTool로 알려 준다.
export type PdfTool = 'text' | 'mark' | 'sign' | 'photo' | 'redact';
let tool: PdfTool = 'text';
let markImage: () => SignImage | string | null = () => null; // 표시 도구가 놓을 것: ✓·○·✕ 그림 또는 날짜 글자
let lastSign: SignImage | null = null; // 서명 도구에서 빈 자리를 다시 누르면 같은 서명을 또 놓는다
let gen = 0; // 시작·정리 세대. 비동기 시작 도중 정리되면 늦게 온 결과를 버린다.

// ── 되돌리기(메모리만) ──────────────────────────────────────
// 되돌리기 한 칸. 칸 값 바꾸기·체크·라디오·서명·글상자(놓기·빼기·옮기기·고치기) 각각이 한 칸이다.
// 상태는 values·placed·texts에만 있고 완료 전까지 아무것도 쓰지 않는다.
type Step =
  | { t: 'field'; name: string; before: string | boolean; after: string | boolean }
  // 한 번에 채우기: 여러 글자 칸을 한 번에 넣어 되돌리기 한 칸으로 묶는다.
  | { t: 'fields'; items: { name: string; before: string | boolean; after: string | boolean }[] }
  | { t: 'sign-add' | 'sign-remove'; p: Placed; idx: number }
  | { t: 'sign-move'; p: Placed; bx: number; by: number; ax: number; ay: number }
  | { t: 'text-add' | 'text-remove'; b: TextBox; idx: number }
  | { t: 'text-move'; b: TextBox; bx: number; by: number; ax: number; ay: number }
  | { t: 'text-edit'; b: TextBox; before: string; after: string }
  | { t: 'redact-add' | 'redact-remove'; r: RedactRect; idx: number };

let undoSteps: Step[] = []; // 되돌릴 이전 상태들
let redoSteps: Step[] = []; // 되돌린 뒤 다시 갈 상태들
let onHistory: (() => void) | null = null;
const signUrls = new Set<string>(); // 놓은 서명 그림 주소. 되돌리기로 다시 붙일 수 있으니 정리 때까지 살려 둔다.

const fireHistory = () => onHistory?.();

// 바꾸기 직전이 아니라 "바꾼 뒤" 한 칸을 올린다(before·after를 함께 적어 둔다).
// 새 편집이 시작됐으니 다시 하기 대열은 무효가 된다. 넘치면 가장 오래된 칸부터 버린다.
function pushStep(s: Step) {
  undoSteps.push(s);
  redoSteps = [];
  if (undoSteps.length > 100) undoSteps.shift();
  fireHistory();
}

// 서명을 화면에서 뗀다. 그림 주소와 요소는 되돌리기를 위해 남겨 둔다.
function detachSign(p: Placed) {
  p.el.remove();
  placed = placed.filter((q) => q !== p);
}

// 서명을 원래 자리(요소에 새겨진 좌표)에 다시 붙인다.
function attachSign(p: Placed, idx: number) {
  const st = pdfState();
  if (!st) return;
  st.pageEls[p.page]?.appendChild(p.el);
  place(p.el, [p.x, p.y, p.w, p.h]);
  placed.splice(Math.min(Math.max(0, idx), placed.length), 0, p);
}

// 글상자를 화면에서 떼고, 원래 자리(요소에 새겨진 좌표)에 다시 붙인다. 서명과 같은 길.
function detachTextBox(b: TextBox) {
  b.el.remove();
  texts = texts.filter((q) => q !== b);
}

function attachTextBox(b: TextBox, idx: number) {
  const st = pdfState();
  if (!st) return;
  st.pageEls[b.page]?.appendChild(b.el);
  renderTextBox(b); // 글자·크기·자리를 다시 옮겨 적고 쪽 안으로 들여 놓는다
  texts.splice(Math.min(Math.max(0, idx), texts.length), 0, b);
}

function detachRedact(r: RedactRect) {
  r.el.remove();
  redacts = redacts.filter((q) => q !== r);
}

function attachRedact(r: RedactRect, idx: number) {
  const st = pdfState();
  if (!st) return;
  st.pageEls[r.page]?.appendChild(r.el);
  place(r.el, [r.x, r.y, r.w, r.h]);
  redacts.splice(Math.min(Math.max(0, idx), redacts.length), 0, r);
}

function applyStep(s: Step, dir: 'undo' | 'redo') {
  if (s.t === 'field') {
    values.set(s.name, dir === 'undo' ? s.before : s.after);
    paintAll(s.name);
  } else if (s.t === 'fields') {
    for (const it of s.items) {
      values.set(it.name, dir === 'undo' ? it.before : it.after);
      paintAll(it.name);
    }
  } else if (s.t === 'sign-move') {
    s.p.x = dir === 'undo' ? s.bx : s.ax;
    s.p.y = dir === 'undo' ? s.by : s.ay;
    place(s.p.el, [s.p.x, s.p.y, s.p.w, s.p.h]);
  } else if (s.t === 'sign-add') {
    if (dir === 'undo') detachSign(s.p); else attachSign(s.p, s.idx);
  } else if (s.t === 'text-move') {
    s.b.x = dir === 'undo' ? s.bx : s.ax;
    s.b.y = dir === 'undo' ? s.by : s.ay;
    renderTextBox(s.b);
  } else if (s.t === 'text-edit') {
    s.b.text = dir === 'undo' ? s.before : s.after;
    renderTextBox(s.b);
  } else if (s.t === 'text-add') {
    if (dir === 'undo') detachTextBox(s.b); else attachTextBox(s.b, s.idx);
  } else if (s.t === 'text-remove') {
    if (dir === 'undo') attachTextBox(s.b, s.idx); else detachTextBox(s.b);
  } else if (s.t === 'sign-remove') {
    if (dir === 'undo') attachSign(s.p, s.idx); else detachSign(s.p);
  } else if (s.t === 'redact-add') {
    if (dir === 'undo') detachRedact(s.r); else attachRedact(s.r, s.idx);
  } else if (s.t === 'redact-remove') {
    if (dir === 'undo') attachRedact(s.r, s.idx); else detachRedact(s.r);
  }
}

/** 되돌리기: 직전 한 칸을 물린다. 되돌릴 것이 없으면 false. */
export function pdfUndo(): boolean {
  const s = undoSteps.pop();
  if (!s) return false;
  applyStep(s, 'undo');
  redoSteps.push(s);
  fireHistory();
  return true;
}

/** 다시 하기: 물렸던 한 칸을 되풀이한다. 할 것이 없으면 false. */
export function pdfRedo(): boolean {
  const s = redoSteps.pop();
  if (!s) return false;
  applyStep(s, 'redo');
  undoSteps.push(s);
  fireHistory();
  return true;
}

export const pdfCanUndo = () => undoSteps.length > 0;
export const pdfCanRedo = () => redoSteps.length > 0;

// 상단 바의 되돌리기·다시 하기 단추 상태가 바뀔 때 불린다(main.ts가 HWP 쪽과 함께 묶어 쓴다).
export function onPdfUndoStateChange(cb: () => void): void {
  onHistory = cb;
  fireHistory();
}

const scale = getScale; // 배율의 단일 출처(zoom.ts)
const px = (v: number) => `${v * scale()}px`;

function place(el: HTMLElement, r: number[]) {
  el.style.left = px(r[0]);
  el.style.top = px(r[1]);
  el.style.width = px(r[2]);
  el.style.height = px(r[3]);
}

// 바뀐 값만 덮개에 그린다. 바뀌지 않은 칸은 쪽 그림의 원래 모양이 그대로 보인다.
function paint(f: Field) {
  const v = values.get(f.name);
  const changed = v !== initial.get(f.name);
  f.el.classList.toggle('changed', changed);
  if (f.kind === 'text') {
    f.el.textContent = changed ? String(v ?? '') : '';
    f.el.style.fontSize = `${Math.max(9, Math.min(f.rect[3] * 0.62, 14) * scale())}px`;
  } else {
    f.el.style.fontSize = `${Math.max(8, f.rect[3] * 0.8 * scale())}px`; // ✓ 크기를 칸에 맞춘다
    const on = f.kind === 'check' ? v === true : v === f.on;
    f.el.classList.toggle('on', on);
    f.el.setAttribute('aria-pressed', String(on));
  }
}

function paintAll(name: string) { fields.filter((f) => f.name === name).forEach(paint); }

// 글자 칸: HWP의 .cell-input과 같은 입력 칸을 칸 위에 띄운다. Enter·포커스 해제로 확정.
function openText(f: Field) {
  const pageEl = f.el.parentElement!;
  const input = document.createElement('input');
  input.className = 'cell-input';
  const placeInput = () => {
    input.style.left = px(f.rect[0]);
    input.style.top = px(f.rect[1]);
    input.style.width = `${Math.max(f.rect[2] * scale(), 120)}px`;
    input.style.height = `${Math.max(f.rect[3] * scale(), 36)}px`;
  };
  placeInput();
  const offScale = onScaleChange(placeInput); // 확대·돌림에도 칸 위에 붙어 있게
  input.value = String(values.get(f.name) ?? '');
  if (f.maxLen) input.maxLength = f.maxLen;
  input.placeholder = t("칸에 넣을 글자");
  pageEl.appendChild(input);
  input.focus();
  showFillChips(input, f.hint);
  let done = false;
  const commit = () => {
    if (done) return;
    done = true;
    offScale();
    const before = values.get(f.name);
    const after = input.value;
    values.set(f.name, after);
    input.remove();
    hideFillChips();
    paintAll(f.name);
    if (before !== after) pushStep({ t: 'field', name: f.name, before: before ?? '', after });
  };
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) commit(); });
  input.addEventListener('blur', commit);
}

// 글상자 입력 칸: 칸의 openText와 같은 입력 칸을 그 자리에 띄운다(칩 줄·Enter·포커스 해제 확정까지
// 같은 길). 확정한 글자를 onCommit으로 돌려 준다. 빈 글자의 뜻(놓지 않는다·뺀다)은 부르는 곳이 정한다.
// geo는 띄운 뒤에도 바뀔 수 있어(주변 글자를 읽은 뒤 자리를 옮긴다) 갖고 있는 쪽에서 다시 잡게 한다.
function openTextInput(o: {
  pageIdx: number;
  geo: { x: number; y: number; size: number; widthPt: number };
  initial: string; hint: string | null; onCommit: (text: string) => void;
}): { replace: () => void; rechips: (hint: string | null) => void } {
  const st = pdfState();
  const pageEl = st?.pageEls[o.pageIdx];
  if (!st || !pageEl) return { replace: () => {}, rechips: () => {} };
  const input = document.createElement('input');
  input.className = 'cell-input';
  input.placeholder = t("넣을 글자");
  const placeInput = () => {
    input.style.left = px(o.geo.x);
    input.style.top = px(o.geo.y);
    input.style.width = `${Math.max(o.geo.widthPt * scale(), 120)}px`;
    input.style.height = `${Math.max(o.geo.size * scale(), 36)}px`;
  };
  placeInput();
  const offScale = onScaleChange(placeInput); // 확대·돌림에도 같은 자리에 붙어 있게
  input.value = o.initial;
  pageEl.appendChild(input);
  input.focus();
  showFillChips(input, o.hint);
  let done = false;
  const commit = () => {
    if (done) return;
    done = true;
    offScale();
    const text = input.value;
    input.remove();
    hideFillChips();
    o.onCommit(text);
  };
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) commit(); });
  input.addEventListener('blur', commit);
  // 자리 다시 잡기. 이미 확정해 입력 칸이 없어졌으면 아무 일도 하지 않는다.
  return {
    replace: () => placeInput(),
    rechips: (hint: string | null) => { if (input.isConnected) showFillChips(input, hint); },
  };
}

function tapField(f: Field) {
  if (f.kind === 'text') { openText(f); return; }
  const before = values.get(f.name)!;
  const after = f.kind === 'check' ? before !== true : f.on!; // 라디오는 고르기만 한다(끄기는 다른 단추를 고른다).
  if (before === after) return; // 이미 그렇다(라디오를 다시 누름): 칸에도, 되돌리기에도 남기지 않는다.
  values.set(f.name, after);
  pushStep({ t: 'field', name: f.name, before, after });
  paintAll(f.name);
}

// 쪽의 글자 조각을 화면 좌표(배율 1)로 옮겨 둔다. 라벨 찾기에만 쓴다. 읽지 못하면 빈 목록.
async function pagePieces(page: PDFPageProxy, vp: ReturnType<PDFPageProxy['getViewport']>): Promise<Piece[]> {
  const tc = await page.getTextContent();
  const out: Piece[] = [];
  for (const raw of tc.items as unknown[]) {
    const it = raw as Partial<{ str: unknown; width: unknown; height: unknown; transform: unknown }> | null;
    if (!it || typeof it.str !== 'string' || !it.str.trim()) continue;
    if (typeof it.width !== 'number' || typeof it.height !== 'number' || !Array.isArray(it.transform)) continue;
    // v6에는 사각형 변환이 없어 두 모서리를 각각 바꾼다(collect의 칸 사각형과 같은 길).
    const [x1, y1] = vp.convertToViewportPoint(it.transform[4], it.transform[5]);
    const [x2, y2] = vp.convertToViewportPoint(it.transform[4] + it.width, it.transform[5]);
    out.push({ str: it.str, left: Math.min(x1, x2), right: Math.max(x1, x2), y: Math.max(y1, y2), h: Math.max(1, it.height) });
  }
  return out;
}

// 쪽 글자 조각 캐시(세션 동안). 글상자를 놀 때마다 다시 읽지 않게 한다. 정리 때 비운다.
const piecesCache = new Map<number, Piece[]>();

async function piecesFor(pageIdx: number): Promise<Piece[]> {
  const hit = piecesCache.get(pageIdx);
  if (hit) return hit;
  const st = pdfState();
  if (!st) return [];
  const my = gen; // 읽는 동안 문서가 닫히거나 바뀌면 캐시에 넣지 않는다
  try {
    const page = await st.pdf.getPage(pageIdx + 1);
    const pieces = await pagePieces(page, page.getViewport({ scale: 1 }));
    if (my !== gen) return [];
    piecesCache.set(pageIdx, pieces);
    return pieces;
  } catch {
    return [];
  }
}

// 누른 자리(바닥선 ±80pt) 주변 글자 높이의 중간값이 그 자리의 글자 크기다. 주변에 글자가 없으면 11pt,
// 7~24pt로 잘라 둔다(스캔본의 큰 제목이나 작은 주석에 덜 튀게).
function nearbySize(pieces: Piece[], y: number): number {
  const hs = pieces.filter((p) => Math.abs(p.y - y) <= 80).map((p) => p.h).sort((a, b) => a - b);
  if (!hs.length) return 11;
  const mid = hs.length >> 1;
  const median = hs.length % 2 ? hs[mid] : (hs[mid - 1] + hs[mid]) / 2;
  return Math.min(24, Math.max(7, median));
}

// 글상자 위쪽 자리. 누른 높이에 글자 줄이 있으면 그 줄의 바닥선에 맞춘다("성명:" 옆에 쓰면 같은 줄에 앉게).
// 저장 때 바닥선은 위 + size*0.85로 잡으므로(finishPdfEdit) 같은 비율로 되짚는다. 줄이 없으면 누른 자리가 글자 가운데.
function boxTop(pieces: Piece[], tapY: number, size: number): number {
  let best: Piece | null = null;
  for (const p of pieces) {
    if (tapY < p.y - p.h * 1.3 || tapY > p.y + p.h * 0.6) continue; // 그 줄의 글자 높이 안(조금 넉넉히)
    if (!best || Math.abs(p.y - p.h / 2 - tapY) < Math.abs(best.y - best.h / 2 - tapY)) best = p;
  }
  return best ? best.y - size * 0.85 : tapY - size * 0.6;
}

// 칸 바로 왼쪽의 라벨 글자. 같은 줄에서 가까운 조각부터 이어 붙인다("성" + "명"처럼 나뉜 표도 있다).
function leftLabel(pieces: Piece[], rect: number[]): string | null {
  const fx = rect[0], fy = rect[1], fh = rect[3];
  const line = pieces
    .filter((p) => {
      const overlap = Math.min(fy + fh, p.y + p.h * 0.25) - Math.max(fy, p.y - p.h); // 바닥선 밴드와 칸의 겹침
      return overlap >= Math.min(fh, p.h) * 0.5 && p.right <= fx + 2 && fx - p.right <= 200;
    })
    .sort((a, b) => b.right - a.right); // 칸에서 가까운 것부터
  if (!line.length) return null;
  const parts = [line[0].str];
  let left = line[0].left;
  for (let k = 1; k < line.length && k < 5; k++) {
    if (left - line[k].right > 24) break; // 많이 어긋진 조각은 다른 말로 본다
    parts.unshift(line[k].str);
    left = line[k].left;
  }
  // 조각 사이를 띄운다("Full"+"name"→"Full name"; 한글은 정규화가 공백을 걷어 "성 명"→성명 그대로).
  return parts.join(' ').replace(/\s+/g, ' ').trim() || null;
}

// 칸 바로 위쪽의 가까운 제목·역할 글("■ 학생 정보", "Parent"). 칸 가로 범위에 겹치고
// 바닥선이 칸 위 100pt 안에 든 조각 가운데 가장 낮은 줄을 왼쪽부터 이어 붙인다.
function aboveLabel(pieces: Piece[], rect: number[]): string | null {
  const [fx, fy, fw] = [rect[0], rect[1], rect[2]];
  const near = pieces
    .filter((p) => {
      if (p.y > fy + 2 || fy - p.y > 100) return false;
      const overlap = Math.min(fx + fw, p.right) - Math.max(fx, p.left);
      return overlap >= Math.min(fw, Math.max(1, p.right - p.left)) * 0.3;
    })
    .sort((a, b) => b.y - a.y); // 칸에서 가까운(낮은) 줄부터
  if (!near.length) return null;
  const top = near[0].y;
  const line = near.filter((p) => Math.abs(p.y - top) <= Math.max(2, p.h * 0.5));
  line.sort((a, b) => a.left - b.left);
  return line.map((p) => p.str).join(' ').replace(/\s+/g, ' ').trim() || null;
}

async function collect(page: PDFPageProxy, i: number, pageEl: HTMLElement) {
  const vp = page.getViewport({ scale: 1 });
  const anns = (await page.getAnnotations({ intent: 'display' })) as Widget[];
  // 글자 칸의 왼쪽 라벨 찾기에 쓴다. 글자 칸이 없는 쪽은 읽기를 건너뛴다.
  // piecesFor의 캐시를 같이 쓰니(시작할 때 미리 데운다) 여기서 읽은 조각이 글상자에도 쓰인다.
  const hasText = anns.some((a) => a.subtype === 'Widget' && a.fieldType === 'Tx' && !a.readOnly && !a.hidden);
  const pieces = hasText ? await piecesFor(i) : [];
  for (const a of anns) {
    if (a.subtype !== 'Widget' || a.readOnly || a.hidden || !a.fieldName) continue;
    let kind: Kind;
    if (a.fieldType === 'Tx') kind = 'text';
    else if (a.fieldType === 'Btn' && a.checkBox) kind = 'check';
    else if (a.fieldType === 'Btn' && a.radioButton && a.buttonValue) kind = 'radio';
    else continue; // 목록·콤보·서명 칸·누름 단추는 아직 다루지 않는다.
    // v6에는 사각형 변환이 없어 두 모서리를 각각 바꾼다(회전된 쪽에서도 맞는다).
    const [x1, y1] = vp.convertToViewportPoint(a.rect[0], a.rect[1]);
    const [x2, y2] = vp.convertToViewportPoint(a.rect[2], a.rect[3]);
    const rect = [Math.min(x1, x2), Math.min(y1, y2), Math.abs(x2 - x1), Math.abs(y2 - y1)];
    const name = a.fieldName;
    if (!initial.has(name)) {
      const raw = a.fieldValue;
      const v = kind === 'text' ? (typeof raw === 'string' ? raw : Array.isArray(raw) ? raw.join(', ') : '')
        : kind === 'check' ? typeof raw === 'string' && raw !== 'Off' && raw === a.exportValue
        : typeof raw === 'string' ? raw : 'Off';
      initial.set(name, v);
      values.set(name, v);
    }
    const el = document.createElement('button');
    el.type = 'button';
    el.className = `pdf-field ${kind}`;
    el.setAttribute('aria-label', a.alternativeText || name);
    place(el, rect);
    pageEl.appendChild(el);
    // 라벨 후보: 보조 이름(alt) → 왼쪽 라벨 → 위쪽 제목/역할 글. 한 번에 채우기가 쓴다.
    const alt = a.alternativeText || null;
    const left = kind === 'text' ? leftLabel(pieces, rect) : null;
    const above = kind === 'text' ? aboveLabel(pieces, rect) : null;
    const f: Field = {
      name, kind, page: i, rect, on: a.buttonValue, maxLen: a.maxLen || undefined,
      // 칩 힌트: 보조 이름 → 왼쪽 라벨 → 칸 이름 순으로 키워드(성명·연락처 따위)에 걸리는 첫 후보.
      hint: kind === 'text' ? pickFieldHint([alt, left, name]) : a.alternativeText || name,
      alt, left, above,
      el,
    };
    el.addEventListener('click', (e) => { e.stopPropagation(); tapOnField(f, e); });
    fields.push(f);
    paint(f);
  }
}

/** 고치기 시작: 칸 덮개를 얹는다. 채울 칸이 없으면 알려 주고 서명만 받는다. */
export async function startPdfEdit(deps: Ui) {
  const st = pdfState();
  if (!st || active) return;
  ui = deps;
  active = true;
  const my = ++gen;
  setPdfStatus(t("고치는 중"));
  try {
    for (let i = 0; i < st.pdf.numPages; i++) {
      const page = await st.pdf.getPage(i + 1);
      if (my !== gen) return;
      await collect(page, i, st.pageEls[i]);
      if (my !== gen) return;
      void piecesFor(i); // 글상자를 놀 때 주변 글자를 곧바로 쓰게 미리 데운다(기다리지 않는다)
    }
  } catch (e) {
    console.error('S0 pdf fields failed', e);
  }
  if (my === gen && !fields.length) ui.toast(t("입력 칸이 없는 문서예요. 쓸 자리를 누르면 글자를 넣을 수 있어요"));
}

/** 문서의 "(인)·(서명)" 자리(쪽 px). 글자를 못 읽는 스캔본은 빈 목록. */
export async function pdfSignSpots(): Promise<Spot[]> {
  const st = pdfState();
  if (!st) return [];
  const out: Spot[] = [];
  for (let i = 0; i < st.pageEls.length; i++) out.push(...spotsInPieces(i, await piecesFor(i)));
  return out;
}
export const pdfPageEls = () => pdfState()?.pageEls ?? [];
/** 자리 표시를 눌렀을 때: 쪽 좌표 (cx, cy)를 가운데로 놓는다. */
export function pdfPlaceSpot(pageIdx: number, cx: number, cy: number, sign: SignImage) {
  const st = pdfState();
  if (!st) return;
  const r = st.pageEls[pageIdx].getBoundingClientRect();
  const s = scale();
  pending = null;
  placeAt(pageIdx, { clientX: r.left + cx * s, clientY: r.top + cy * s } as MouseEvent, sign, { exact: true }); // "(인)" 글자 자체가 자리
}

/** 서명 시트에서 "넣기"를 고른 뒤: 다음에 누르는 자리에 놓는다. */
export function armPdfSign(sign: SignImage) {
  if (!active) return;
  pending = sign;
  lastSign = sign;
  ui.toast(sign.desc === '사진' ? t("사진을 넣을 자리를 누르세요") : t("서명을 넣을 자리를 누르세요"));
}

/** 도구 막대가 바뀔 때. mark는 표시 도구가 놓을 그림을 돌려주는 함수. */
export function setPdfTool(t: PdfTool, mark?: () => SignImage | string | null) {
  tool = t;
  if (mark) markImage = mark;
  if (t !== 'sign' && t !== 'photo') pending = null;
}

// 칸 위를 눌렀을 때: 도구에 따라 칸을 채우거나, 칸 위에 그림을 놓는다.
function tapOnField(f: Field, e: MouseEvent) {
  if (tool === 'redact') return; // 가리기는 끌기(pointer)로만 다룬다
  selectPdfItem(null);
  if (pending) { placeAt(f.page, e, pending); return; }
  if (tool === 'mark') {
    if (f.kind !== 'text') { tapField(f); return; } // 체크·라디오 칸은 칸 자체를 켠다(파일에 값으로 남는다)
    const m = markImage();
    if (typeof m === 'string') pdfTextAt(f.page, e, m);
    else if (m) placeAt(f.page, e, m);
    return;
  }
  if ((tool === 'sign' || tool === 'photo') && lastSign) { placeAt(f.page, e, lastSign); return; }
  tapField(f);
}

/** 칸 바깥(쪽 빈 곳)을 눌렀을 때. main.ts가 고치기 중 PDF 쪽 클릭을 여기로 넘긴다. */
export function pdfTap(pageIdx: number, e: MouseEvent) {
  if (!active) return;
  if (tool === 'redact') return; // 가리기는 끌기(pointer)로만 다룬다
  selectPdfItem(null);
  if (pending) { placeAt(pageIdx, e, pending); return; }
  if (tool === 'mark') {
    const m = markImage();
    if (typeof m === 'string') pdfTextAt(pageIdx, e, m);
    else if (m) placeAt(pageIdx, e, m);
    return;
  }
  if (tool === 'sign' || tool === 'photo') { if (lastSign) placeAt(pageIdx, e, lastSign); else ui.toast(tool === 'photo' ? t("아래 사진을 눌러 사진을 고르세요") : t("아래 서명·도장을 눌러 서명을 고르세요")); return; }
  pdfTextAt(pageIdx, e);
}

// 글자 넣기: 칸 없는 자리를 누르면 그 자리에 글상자를 놓는다.
// 크기는 누른 자리 주변 글자의 중간값으로 재고, preset이 있으면(표시 도구의 오늘 날짜) 입력 없이 바로 놓는다.
async function pdfTextAt(pageIdx: number, e: MouseEvent, preset?: string) {
  const st = pdfState();
  const pageEl = st?.pageEls[pageIdx];
  if (!st || !pageEl) return;
  const r = pageEl.getBoundingClientRect();
  const s = scale();
  const tapX = (e.clientX - r.left) / s;
  const tapY = (e.clientY - r.top) / s;
  const my = gen; // 주변 글자를 읽는 동안 문서가 닫히면 이어지는 놓기를 그만둔다
  if (preset !== undefined) {
    if (!preset) return;
    // 바로 놓기: 입력이 없으니 주변 크기를 읽고 놓는다. 읽기를 기다려도 잃는 것이 없다.
    const pieces = await piecesFor(pageIdx);
    if (my !== gen || !active) return;
    const size = nearbySize(pieces, tapY);
    const b = placeTextBox(pageIdx, tapX, boxTop(pieces, tapY, size), size, preset);
    if (b) pushStep({ t: 'text-add', b, idx: texts.length - 1 });
    return;
  }
  // 입력 칸은 누르는 대로 띄운다 — iOS WebKit은 사용자 누르기가 끝난 뒤의 focus()에는 글쇠 판을 올리지
  // 않는다. 캐시에 주변 글자가 있으면 바로 정확한 크기·자리·칩이고, 없으면(문서를 막 연 직후) 11pt로
  // 띄운 뒤 읽기가 끝나면 자리와 칩을 다시 잡는다.
  const cached = piecesCache.get(pageIdx);
  const size0 = nearbySize(cached ?? [], tapY);
  const geo = { x: tapX, y: boxTop(cached ?? [], tapY, size0), size: size0, widthPt: 160 };
  const opener = openTextInput({
    pageIdx, geo, initial: '',
    hint: cached ? pickFieldHint([leftLabel(cached, [tapX, geo.y, 0, size0])]) : null,
    onCommit: (text) => {
      if (!text) return; // 빈 글자: 아무것도 놓지 않고, 되돌리기 칸도 남기지 않는다
      const b = placeTextBox(pageIdx, geo.x, geo.y, geo.size, text);
      if (b) pushStep({ t: 'text-add', b, idx: texts.length - 1 });
    },
  });
  if (cached) return;
  const pieces = await piecesFor(pageIdx);
  if (my !== gen || !active) return;
  geo.size = nearbySize(pieces, tapY);
  geo.y = boxTop(pieces, tapY, geo.size);
  opener.replace();
  opener.rechips(pickFieldHint([leftLabel(pieces, [tapX, geo.y, 0, geo.size])]));
}

// ── 글상자 ──────────────────────────────────────────────
// 쪽 위에 글상자를 놓는다. 요소에 폭을 정하지 않아 내용에 맞게 줄어드니, 실제 크기는 그린 뒤 잰다.
function placeTextBox(pageIdx: number, x: number, y: number, size: number, text: string): TextBox | null {
  const st = pdfState();
  const pageEl = st?.pageEls[pageIdx];
  if (!st || !pageEl) return null;
  const el = document.createElement('div');
  el.className = 'pdf-text';
  const label = document.createElement('span');
  label.className = 'pdf-text-t';
  const xBtn = document.createElement('button');
  xBtn.type = 'button';
  xBtn.className = 'pdf-text-x';
  xBtn.setAttribute('aria-label', t("글자 빼기"));
  xBtn.textContent = '×';
  const hit = document.createElement('span');
  hit.className = 'hit';
  el.append(label, hit, xBtn); // label이 첫 자식이어야 한다(renderTextBox)
  label.textContent = text;
  el.style.fontSize = px(size);
  el.style.left = px(x);
  el.style.top = px(y);
  pageEl.appendChild(el);
  const b: TextBox = { page: pageIdx, x, y, size, text, el };
  selectPdfItem(el);
  clampTextBox(b); // 긴 글자는 쪽 안으로 들여 놓는다
  texts.push(b);
  const s = scale();
  wireTextDrag(b, pageEl.clientWidth / s, pageEl.clientHeight / s);
  xBtn.addEventListener('click', (ev) => {
    ev.stopPropagation();
    const idx = texts.indexOf(b);
    detachTextBox(b); // 요소는 되돌리기를 위해 남겨 둔다(정리 때 치운다)
    pushStep({ t: 'text-remove', b, idx });
  });
  return b;
}

// 글상자를 쪽 안에 둔다. 내용에 따라 실제 크기가 정해지므로 그려진 요소를 잰다.
function clampTextBox(b: TextBox) {
  const st = pdfState();
  const pageEl = st?.pageEls[b.page];
  if (!st || !pageEl) return;
  const s = scale();
  const pw = pageEl.clientWidth / s, ph = pageEl.clientHeight / s;
  b.x = Math.min(Math.max(0, b.x), Math.max(0, pw - b.el.offsetWidth / s));
  b.y = Math.min(Math.max(0, b.y), Math.max(0, ph - b.el.offsetHeight / s));
  b.el.style.left = px(b.x);
  b.el.style.top = px(b.y);
}

// 글자·크기·자리를 요소에 다시 옮겨 적는다(고치기·되돌리기·확대 축소가 쓴다).
function renderTextBox(b: TextBox) {
  (b.el.firstElementChild as HTMLElement).textContent = b.text;
  b.el.style.fontSize = px(b.size);
  clampTextBox(b); // 붙어 있을 때만 실제 크기를 잴 수 있다
}

// 놓인 글상자를 다시 눌렀을 때: 같은 입력 칸을 띄워 글자를 고친다. 빈 글자로 확정하면 뺀다.
// 누르기(클릭)에서 곧바로 띄우니 iOS에서도 글쇠 판이 오른다.
function editTextBox(b: TextBox) {
  const pieces = piecesCache.get(b.page) ?? [];
  const widthPt = Math.max(160, b.el.offsetWidth / scale()); // 있던 폭보다 좁아지지 않게
  openTextInput({
    pageIdx: b.page,
    geo: { x: b.x, y: b.y, size: b.size, widthPt },
    initial: b.text,
    hint: pickFieldHint([leftLabel(pieces, [b.x, b.y, 0, b.size])]),
    onCommit: (text) => {
      if (!text) { // 빈 글자면 뺀다
        const idx = texts.indexOf(b);
        detachTextBox(b);
        pushStep({ t: 'text-remove', b, idx });
        return;
      }
      if (text === b.text) return; // 그대로면 되돌리기 칸도 남기지 않는다(칸 값과 같은 길)
      const before = b.text;
      b.text = text;
      renderTextBox(b);
      pushStep({ t: 'text-edit', b, before, after: text });
    },
  });
}

// 고른 것 하나에만 ×를 보인다(pdf-text.css). 글상자 여러 개를 나란히 놓으면 ×가 옆 글상자를 가렸다.
// 놓거나 누르면 고르고, 쪽 빈 곳·칸을 누르면 고른 것을 없앤다(놓는 누르기는 placeAt가 다시 고른다).
let selEl: HTMLElement | null = null;
function selectPdfItem(el: HTMLElement | null) {
  if (selEl === el) return;
  selEl?.classList.remove('sel');
  selEl = el;
  el?.classList.add('sel');
}

function placeAt(pageIdx: number, e: MouseEvent, sign: SignImage, opts?: { exact?: boolean }) {
  const st = pdfState();
  if (!st) return;
  clearSpots(); // 어디에 놓든 "(인)" 자리 표시는 거둔다
  const pageEl = st.pageEls[pageIdx];
  const r = pageEl.getBoundingClientRect();
  const s = scale();
  if (sign === pending) pending = null;
  const exact = !!opts?.exact; // "(인)" 자리처럼 글자 자체가 목표인 때는 피하지 않는다
  let w = sign.wMm ? (sign.wMm / 25.4) * 72 : SIGN_W_PT;
  let h = (w * sign.hPx) / Math.max(1, sign.wPx);
  if (h > SIGN_MAX_H_PT) { h = SIGN_MAX_H_PT; w = (h * sign.wPx) / Math.max(1, sign.hPx); }
  const pw = r.width / s, ph = r.height / s;
  // 누른 자리를 서명 가운데로, 쪽 밖으로 나가지 않게.
  let x = Math.min(Math.max(0, (e.clientX - r.left) / s - w / 2), Math.max(0, pw - w));
  let y = Math.min(Math.max(0, (e.clientY - r.top) / s - h / 2), Math.max(0, ph - h));
  // 누른 자리가 날짜·성명 줄 위거나 놓아 둔 글상자·서명과 겹치면 빈 곳으로 민다(표시 ✓는 누른 자리 그대로).
  // 쪽 글자는 편집 시작 때 미리 읽어 두니(piecesFor) 기다리지 않고 쓴다.
  let moved = false;
  if (!exact && sign.desc !== '표시') {
    const blocks: Rect[] = [];
    for (const q of piecesCache.get(pageIdx) ?? []) blocks.push({ x: q.left, y: q.y - q.h, w: q.right - q.left, h: q.h * 1.2 });
    for (const q of placed) if (q.page === pageIdx && q.el.isConnected) blocks.push({ x: q.x, y: q.y, w: q.w, h: q.h });
    for (const b of texts) if (b.page === pageIdx && b.el.isConnected) blocks.push({ x: b.x, y: b.y, w: b.el.offsetWidth / s, h: b.el.offsetHeight / s });
    const spot = freeSpot({ x, y, w, h }, blocks, { w: pw, h: ph });
    x = spot.rect.x;
    y = spot.rect.y;
    moved = spot.moved;
  }
  const url = URL.createObjectURL(new Blob([sign.bytes as BlobPart], { type: signMime(sign) }));
  signUrls.add(url); // 되돌리기로 다시 붙일 수 있으니 정리 때까지 살려 둔다
  const el = document.createElement('div');
  el.className = 'pdf-sign';
  const what = sign.desc ?? '서명';
  if (getLocale() !== 'ko') {
    const shown = what === '사진' ? t("사진") : what === '도장' ? t("도장") : what === '표시' ? t("표시") : t("서명");
    el.innerHTML = `<img alt="${shown}"><span class="hit"></span><button type="button" class="pdf-sign-x" aria-label="${t("{what} 빼기", { what: shown })}">×</button>`;
  } else {
    el.innerHTML = `<img alt="${what}"><span class="hit"></span><button type="button" class="pdf-sign-x" aria-label="${what} 빼기">×</button>`;
  }
  el.querySelector('img')!.src = url;
  const p: Placed = { page: pageIdx, x, y, w, h, sign, el, url };
  place(el, [x, y, w, h]);
  pageEl.appendChild(el);
  placed.push(p);
  pushStep({ t: 'sign-add', p, idx: placed.length - 1 });
  wireDrag(p, pw, ph);
  selectPdfItem(el); // 막 놓은 것을 고른 것으로 두어 ×가 보인다
  el.querySelector('.pdf-sign-x')!.addEventListener('click', (ev) => {
    ev.stopPropagation();
    const idx = placed.indexOf(p);
    detachSign(p); // 그림 주소는 되돌리기를 위해 남겨 둔다(정리 때 치운다)
    pushStep({ t: 'sign-remove', p, idx });
  });
  if (moved) ui.toast(t("글자를 가리지 않게 빈 곳에 놓았어요"));
  else if (what === '서명') ui.toast(t("끌어서 자리를 옮길 수 있어요"));
}

// 끌어서 옮기기: 같은 쪽 안에서만. 포인터를 잡아 두어 손가락이 덮개 밖으로 나가도 따라온다.
// 한 번의 끌기(누르고 떼기)가 되돌리기 한 칸이다.
function wireDrag(p: Placed, pw: number, ph: number) {
  let start: { cx: number; cy: number; x: number; y: number } | null = null;
  p.el.addEventListener('click', (e) => e.stopPropagation()); // 서명을 눌러도 아래 칸이 열리지 않게
  p.el.addEventListener('pointerdown', (e) => {
    if ((e.target as HTMLElement).classList.contains('pdf-sign-x')) return;
    e.preventDefault();
    p.el.setPointerCapture(e.pointerId);
    selectPdfItem(p.el);
    start = { cx: e.clientX, cy: e.clientY, x: p.x, y: p.y };
    p.el.classList.add('dragging');
  });
  p.el.addEventListener('pointermove', (e) => {
    if (!start) return;
    const s = scale();
    p.x = Math.min(Math.max(0, start.x + (e.clientX - start.cx) / s), Math.max(0, pw - p.w));
    p.y = Math.min(Math.max(0, start.y + (e.clientY - start.cy) / s), Math.max(0, ph - p.h));
    place(p.el, [p.x, p.y, p.w, p.h]);
  });
  const end = () => {
    if (start && (p.x !== start.x || p.y !== start.y)) pushStep({ t: 'sign-move', p, bx: start.x, by: start.y, ax: p.x, ay: p.y });
    start = null;
    p.el.classList.remove('dragging');
  };
  p.el.addEventListener('pointerup', end);
  p.el.addEventListener('pointercancel', end);
}

// 글상자 끌기: 서명의 끌기와 같은 길. 다만 누르고 거의 움직이지 않고 떼면 "다시 고치기" 누르기로 본다.
// 한 번의 끌기(누르고 떼기)가 되돌리기 한 칸이다.
function wireTextDrag(b: TextBox, pw: number, ph: number) {
  let start: { cx: number; cy: number; x: number; y: number } | null = null;
  let tap = false; // 누르고 4px 안에서 손을 떼면 누르기다
  b.el.addEventListener('click', (e) => {
    e.stopPropagation(); // 글상자를 눌러도 아래 쪽 누르기(pdfTap)가 함께 불리지 않게
    if (!tap) return;
    tap = false;
    editTextBox(b);
  });
  b.el.addEventListener('pointerdown', (e) => {
    if ((e.target as HTMLElement).classList.contains('pdf-text-x')) return;
    e.preventDefault();
    b.el.setPointerCapture(e.pointerId);
    selectPdfItem(b.el);
    start = { cx: e.clientX, cy: e.clientY, x: b.x, y: b.y };
    tap = true;
    b.el.classList.add('dragging');
  });
  b.el.addEventListener('pointermove', (e) => {
    if (!start) return;
    if (Math.hypot(e.clientX - start.cx, e.clientY - start.cy) > 4) tap = false;
    const s = scale();
    b.x = Math.min(Math.max(0, start.x + (e.clientX - start.cx) / s), Math.max(0, pw - b.el.offsetWidth / s));
    b.y = Math.min(Math.max(0, start.y + (e.clientY - start.cy) / s), Math.max(0, ph - b.el.offsetHeight / s));
    b.el.style.left = px(b.x);
    b.el.style.top = px(b.y);
  });
  const end = () => {
    if (start && (b.x !== start.x || b.y !== start.y)) pushStep({ t: 'text-move', b, bx: start.x, by: start.y, ax: b.x, ay: b.y });
    start = null;
    b.el.classList.remove('dragging');
  };
  b.el.addEventListener('pointerup', end);
  b.el.addEventListener('pointercancel', () => { tap = false; end(); });
}

// ── 직접 가리기 ───────────────────────────────────────
// 가리기 도구에서 쪽을 끌면 검은 상자를 그린다. 끌지 않고 누르면 누른 자리에 한 줄 크기 상자를 놓는다.
// 화면에서는 덮개일 뿐이고, 완료 때 그 쪽을 그림으로 굳혀 밑의 글자층까지 없앤다(finishPdfEdit).
const TAP_BOX = { w: 120, h: 18 }; // 누르기만 했을 때 상자(pt): 주민번호 한 줄쯤
let drawing: { pageIdx: number; pid: number; sx: number; sy: number; el: HTMLElement; pw: number; ph: number; moved: boolean } | null = null;

function pagePoint(pageEl: HTMLElement, e: PointerEvent) {
  const r = pageEl.getBoundingClientRect();
  const s = scale();
  return { x: Math.min(Math.max(0, (e.clientX - r.left) / s), r.width / s), y: Math.min(Math.max(0, (e.clientY - r.top) / s), r.height / s), pw: r.width / s, ph: r.height / s };
}

function addRedact(pageIdx: number, x: number, y: number, w: number, h: number, el: HTMLElement): RedactRect {
  el.className = 'pdf-redact';
  el.setAttribute('role', 'img');
  el.setAttribute('aria-label', t("가린 자리"));
  const xBtn = document.createElement('button');
  xBtn.type = 'button';
  xBtn.className = 'pdf-sign-x';
  xBtn.setAttribute('aria-label', t("가리기 빼기"));
  xBtn.textContent = '×';
  const hit = document.createElement('span');
  hit.className = 'hit';
  el.append(hit, xBtn);
  const r: RedactRect = { page: pageIdx, x, y, w, h, el };
  place(el, [x, y, w, h]);
  redacts.push(r);
  el.addEventListener('pointerdown', (ev) => ev.stopPropagation()); // 상자 위에서 새로 그리지 않는다
  el.addEventListener('click', (ev) => ev.stopPropagation());
  xBtn.addEventListener('click', (ev) => {
    ev.stopPropagation();
    const idx = redacts.indexOf(r);
    detachRedact(r);
    pushStep({ t: 'redact-remove', r, idx });
  });
  pushStep({ t: 'redact-add', r, idx: redacts.length - 1 });
  return r;
}

pagesEl.addEventListener('pointerdown', (e) => {
  if (!active || tool !== 'redact' || drawing || !e.isPrimary) return;
  const target = e.target as HTMLElement;
  if (target.closest('.pdf-sign, .pdf-text, .pdf-redact, .cell-input')) return;
  const pageEl = target.closest<HTMLDivElement>('.page');
  const st = pdfState();
  if (!pageEl || !st) return;
  const pageIdx = st.pageEls.indexOf(pageEl);
  if (pageIdx < 0) return;
  e.preventDefault();
  const p = pagePoint(pageEl, e);
  const el = document.createElement('div');
  el.className = 'pdf-redact drawing';
  place(el, [p.x, p.y, 0, 0]);
  pageEl.appendChild(el);
  pageEl.setPointerCapture(e.pointerId);
  drawing = { pageIdx, pid: e.pointerId, sx: p.x, sy: p.y, el, pw: p.pw, ph: p.ph, moved: false };
});

pagesEl.addEventListener('pointermove', (e) => {
  if (!drawing || e.pointerId !== drawing.pid) return;
  const st = pdfState();
  const pageEl = st?.pageEls[drawing.pageIdx];
  if (!pageEl) return;
  const p = pagePoint(pageEl, e);
  if (Math.abs(p.x - drawing.sx) * scale() > 6 || Math.abs(p.y - drawing.sy) * scale() > 6) drawing.moved = true;
  place(drawing.el, [Math.min(p.x, drawing.sx), Math.min(p.y, drawing.sy), Math.abs(p.x - drawing.sx), Math.abs(p.y - drawing.sy)]);
});

function endDraw(e: PointerEvent, cancel: boolean) {
  if (!drawing || e.pointerId !== drawing.pid) return;
  const d = drawing;
  drawing = null;
  const st = pdfState();
  const pageEl = st?.pageEls[d.pageIdx];
  if (cancel || !pageEl) { d.el.remove(); return; }
  const p = pagePoint(pageEl, e);
  let x: number, y: number, w: number, h: number;
  if (d.moved) {
    x = Math.min(p.x, d.sx); y = Math.min(p.y, d.sy); w = Math.abs(p.x - d.sx); h = Math.abs(p.y - d.sy);
    if (w < 4 || h < 4) { d.el.remove(); return; } // 선처럼 가는 것은 버린다
  } else {
    // 누르기만 했다: 누른 자리를 가운데로 한 줄 크기 상자, 쪽 밖으로 나가지 않게.
    w = Math.min(TAP_BOX.w, d.pw); h = Math.min(TAP_BOX.h, d.ph);
    x = Math.min(Math.max(0, d.sx - w / 2), d.pw - w); y = Math.min(Math.max(0, d.sy - h / 2), d.ph - h);
  }
  d.el.classList.remove('drawing');
  addRedact(d.pageIdx, x, y, w, h, d.el);
  if (redacts.length === 1) ui.toast(t("저장하면 가린 쪽은 그림으로 바뀌어 아래 글자까지 지워져요"));
}
pagesEl.addEventListener('pointerup', (e) => endDraw(e, false));
pagesEl.addEventListener('pointercancel', (e) => endDraw(e, true));

function teardown() {
  gen++;
  if (drawing) { drawing.el.remove(); drawing = null; }
  active = false;
  selectPdfItem(null);
  pending = null;
  lastSign = null;
  hideFillChips();
  for (const f of fields) f.el.remove();
  for (const p of placed) p.el.remove();
  for (const b of texts) b.el.remove();
  for (const r of redacts) r.el.remove();
  redacts = [];
  pagesEl.querySelectorAll('.page > .cell-input').forEach((n) => n.remove());
  fields = [];
  placed = [];
  texts = [];
  piecesCache.clear(); // 쪽 글자 조각 캐시도 문서와 함께 버린다
  for (const u of signUrls) URL.revokeObjectURL(u); // 뗐다 붙였다로 남은 주소까지 치운다
  signUrls.clear();
  initial.clear();
  values.clear();
  undoSteps = []; // 문서를 다시 여니 되돌릴 지나간 길도 없다
  redoSteps = [];
  fireHistory();
}
pdfHooks.onClose = teardown;

// 확대·축소·화면 돌림: 칸 덮개와 놓은 서명·글상자를 새 배율로 다시 놓는다(글자 크기도 배율을 따른다).
onScaleChange(() => {
  if (!active) return;
  for (const f of fields) { place(f.el, f.rect); paint(f); }
  for (const p of placed) place(p.el, [p.x, p.y, p.w, p.h]);
  for (const b of texts) renderTextBox(b); // 글상자: 자리와 글자 크기를 다시 옮겨 적는다
  for (const r of redacts) place(r.el, [r.x, r.y, r.w, r.h]);
});

export const pdfEditing = () => active;

/** 편집 모드에서 읽은 양식 칸 목록(한 번에 채우기가 라벨을 맞춘다). 같은 이름은 첫 칸만. */
export function pdfFillTargets(): PdfFieldInfo[] {
  const out: PdfFieldInfo[] = [];
  const seen = new Set<string>();
  for (const f of fields) {
    if (seen.has(f.name)) continue;
    seen.add(f.name);
    out.push({
      name: f.name,
      alt: f.alt ?? undefined,
      left: f.left ?? undefined,
      above: f.above ?? undefined,
      page: f.page,
      kind: f.kind === 'text' ? 'text' : 'other',
      empty: f.kind === 'text' && (values.get(f.name) ?? '') === '',
    });
  }
  return out;
}

/** 여러 글자 칸에 값을 한 번에 넣는다. 칸 입력과 같은 경로(값→그리기)이고,
// 되돌리기는 한 칸으로 묶는다. 넣은 칸 수를 돌려준다. */
export function fillPdfFields(vals: { fieldName: string; value: string }[]): number {
  if (!active) return 0;
  const editable = new Set(fields.filter((f) => f.kind === 'text').map((f) => f.name));
  const items: { name: string; before: string; after: string }[] = [];
  for (const { fieldName, value } of vals) {
    if (!editable.has(fieldName)) continue;
    const before = String(values.get(fieldName) ?? '');
    if (before === value) continue;
    values.set(fieldName, value);
    items.push({ name: fieldName, before, after: value });
  }
  if (!items.length) return 0;
  for (const it of items) paintAll(it.name);
  pushStep({ t: 'fields', items });
  return items.length;
}

/** 고친 것이 있는지(완료 전 확인용). */
export function pdfDirty() {
  if (placed.length || texts.length || redacts.length) return true;
  for (const [k, v] of values) if (v !== initial.get(k)) return true;
  return false;
}

/**
 * 바탕 저장용: 지금 편집을 파일에 굽고, 고치기는 그대로 이어간다.
 * 완료와 같은 굽기·다시 열기를 하되, 끝난 뒤 저장된 바이트로 고치기를 다시 시작한다.
 * 저장된 값이 새 기준이 되고(같은 편집이 두 번 구워지지 않는다), 구워진 서명·글상자·
 * 가림은 다시 그린 쪽의 그림이 된다. 되돌리기는 저장 지점부터 다시 시작한다.
 * 고친 것이 없으면 아무것도 안 하고 false, 저장했으면 true.
 */
export async function savePdfEditSnapshot(save: (bytes: Uint8Array) => Promise<unknown>): Promise<boolean> {
  if (!active || !pdfState()) return false;
  (document.activeElement as HTMLElement | null)?.blur?.(); // 열린 칸을 먼저 넣는다(완료 단추와 같다)
  // 고친 것이 없으면 finishPdfEdit를 부르지 않는다(빈 굽기도 teardown으로 화면을 걷는다).
  if (!pdfDirty()) return false;
  const saved = await finishPdfEdit(save);
  if (!saved) return false;
  // 저장된 바이트로 고치기를 다시 시작한다. 저장된 값이 새 기준(initial)이 된다.
  await startPdfEdit(ui);
  return true;
}

/**
 * 완료: 바뀐 값과 서명을 PDF에 기록해 저장하고, 저장한 바이트로 다시 연다.
 * 고친 것이 없으면 아무것도 쓰지 않는다. 저장했으면 true.
 */
export async function finishPdfEdit(save: (bytes: Uint8Array) => Promise<unknown>): Promise<boolean> {
  const st = pdfState();
  if (!active || !st) { teardown(); return false; }
  const edits: FieldEdit[] = [];
  const kinds = new Map(fields.map((f) => [f.name, f.kind] as const));
  for (const [name, v] of values) {
    if (v === initial.get(name)) continue;
    const kind = kinds.get(name)!;
    if (kind === 'text') edits.push({ kind, name, value: String(v) });
    else if (kind === 'check') edits.push({ kind, name, on: v === true });
    else edits.push({ kind, name, value: String(v) });
  }
  const signs: SignPlacement[] = [];
  for (const p of placed) {
    const page = await st.pdf.getPage(p.page + 1);
    const vp = page.getViewport({ scale: 1 });
    // 화면에서 서명의 왼쪽 아래 모서리 → PDF 사용자 공간. 회전된 쪽은 그림도 같은 각도로 돌린다.
    const [x, y] = vp.convertToPdfPoint(p.x, p.y + p.h);
    signs.push({ page: p.page, x, y, w: p.w, h: p.h, rotate: page.rotate, png: p.sign.bytes, fmt: p.sign.fmt });
  }
  // 글상자: 화면의 왼쪽 위 자리 → PDF 사용자 공간. 바닥선은 상자 위에서 대략 0.85 내려온 곳으로 본다
  // (Noto Sans KR의 오름·내림을 대충 맞추는 값이다). 회전된 쪽은 서명과 같이 쪽의 각도로 돌려 적는다.
  const textPuts: TextPlacement[] = [];
  for (const b of texts) {
    const page = await st.pdf.getPage(b.page + 1);
    const vp = page.getViewport({ scale: 1 });
    const [x, y] = vp.convertToPdfPoint(b.x, b.y + b.size * 0.85);
    textPuts.push({ page: b.page, x, y, size: b.size, text: b.text, rotate: page.rotate });
  }
  // 가린 상자: 쪽마다 모은다. 좌표는 화면(배율 1, 회전 반영) 그대로 — redactPdf가 같은 viewport로 그린다.
  const redactPages = new Map<number, RedactBox[]>();
  for (const r of redacts) {
    const list = redactPages.get(r.page + 1) ?? [];
    list.push({ x: r.x, y: r.y, w: r.w, h: r.h });
    redactPages.set(r.page + 1, list);
  }
  const src = st.bytes;
  if (!edits.length && !signs.length && !textPuts.length && !redactPages.size) { teardown(); setPdfStatus(t("읽기 전용")); return false; }
  // 저장이 끝날 때까지 편집 내용(값·서명·글상자·가린 상자)을 버리지 않는다. 저장이 실패하면 그대로 이어서 고칠 수 있다.
  // 저장하는 동안에는 새로 고치지 못하게 active만 내린다(성공하면 reloadPdf가 teardown을 부른다).
  active = false;
  setPdfStatus(t("저장하는 중"));
  const t0 = performance.now();
  let res;
  try {
    const { writePdf } = await import('./pdf-write'); // pdf-lib·fontkit은 저장할 때만 불러온다.
    const fontUrls: Record<FormFontKind, string> = { kr: krFontUrl, jp: jpFontUrl, sc: scFontUrl, tc: tcFontUrl };
    const font = async (kind: FormFontKind) => new Uint8Array(await (await fetch(fontUrls[kind])).arrayBuffer());
    // 한자만 있는 글을 어느 글꼴로 먼저 시도할지 — 앱 언어로 정한다.
    const locale = getLocale();
    const hanOrder: FormFontKind[] = locale === 'ja' ? ['jp', 'sc', 'tc', 'kr']
      : locale === 'zh-Hant' ? ['tc', 'sc', 'jp', 'kr']
      : locale === 'zh-Hans' ? ['sc', 'tc', 'jp', 'kr']
      : ['kr', 'sc', 'tc', 'jp'];
    // 암호 문서: 아는 암호로 풀어 고친 뒤 같은 암호로 다시 잠근다. 암호 없이 열리지만 제한(소유자 암호)만
    // 걸린 문서는 빈 암호로 풀고, 고친 사본은 제한 없이 둔다.
    const password = pdfPassword();
    let plain = src;
    if (password !== undefined) plain = await (await import('./pdf-lock')).unlockPdf(src, password);
    try {
      res = await writePdf(plain, edits, signs, textPuts, font, hanOrder);
    } catch (e) {
      // pdf-lib의 EncryptedPDFError는 압축 빌드에서 이름이 지워지므로 문구로 가린다.
      if (!/is encrypted/.test(String((e as Error | null)?.message)) || password !== undefined) throw e;
      res = await writePdf(await (await import('./pdf-lock')).unlockPdf(src, ''), edits, signs, textPuts, font, hanOrder);
    }
    if (redactPages.size) {
      // 고친 것까지 적은 뒤 가린 쪽을 굳힌다(서명·글상자도 그림 안에 함께 남는다).
      const { redactPdf } = await import('./pdf-redact');
      const task = getDocument({ data: res.bytes.slice() });
      try {
        const proxy = await task.promise;
        const found = [...redactPages].map(([page, boxes]) => ({ page, findings: [], boxes }));
        res = { ...res, bytes: await redactPdf(res.bytes, proxy, found) };
      } finally { void task.destroy(); }
    }
    if (password !== undefined) res = { ...res, bytes: await (await import('./pdf-lock')).relockPdf(res.bytes, password, src) };
    await save(res.bytes);
  } catch (e) {
    active = true; // 저장이 안 됐으니 고치던 내용으로 돌아간다
    setPdfStatus(t("고치는 중"));
    throw e;
  }
  console.log(`S0 pdf save ms=${Math.round(performance.now() - t0)} bytes=${res.bytes.length} edits=${edits.length} signs=${signs.length} texts=${textPuts.length} font=${res.fontBytesUsed} failed=${res.failed.length}`);
  try {
    await reloadPdf(res.bytes);
  } catch (e) {
    teardown(); // 파일에는 저장됐다. 다시 여는 데 실패했으니 화면의 고치기 상태만 거둔다
    throw e;
  }
  if (res.missingChars.length) ui.toast(t("이 글자는 PDF에 넣을 수 없어 빠졌어요: {chars}", { chars: res.missingChars.slice(0, 10).join("") }));
  else if (res.failed.length) ui.toast(t("일부 칸은 넣지 못했어요"));
  noteSuccess('save');
  return true;
}
