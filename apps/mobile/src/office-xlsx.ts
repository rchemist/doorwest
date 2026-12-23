// XLSX 보기(읽기 전용): SheetJS CE(Apache-2.0)로 읽고 HTML 표를 직접 그린다.
// 시트 하나가 "쪽" 하나(.page.xlsx-sheet)이고, 위쪽 칩 모양 시트 탭으로 바꾼다. 보이는 시트만 표를 그린다.
// 병합·열 너비·행 높이·숨긴 행/열·표시 형식(w)·채움색을 따른다. 글꼴·테두리·그림·차트는 첫 판에서 빠진다.
// 큰 시트는 앞부분(ROW_CAP 행 × COL_CAP 열)만 그리고 알린다. 칸 위치는 열 너비·행 높이로 계산하므로
// 그리지 않은 시트에서도 찾기 사각형을 얻는다.
// 고치기(office-xlsx-edit.ts): 칸 값을 시트 XML의 <c>에 직접 쓰고, 화면은 그 행만 다시 그린다.
import { read, utils } from 'xlsx';
import type { CellObject, WorkSheet } from 'xlsx';
import { t } from './i18n.ts';
import type { OfficeDoc, OfficeUi } from './office-types';
import { setSurface } from './zoom';
import { createXlsxEdit } from './office-xlsx-edit';

const ROW_CAP = 2000;
const COL_CAP = 100;
export const HEAD_W = 40; // 행 번호 칸 폭(px)
export const HEAD_H = 22; // 열 이름 줄 높이(px)
const ROW_H = 22; // 기본 행 높이(px)
const COL_W = 72; // 기본 열 폭(px)
const BIG = 20000; // 이보다 칸이 많은 시트는 그리기 전에 "그리는 중"을 먼저 보인다.

export type Sheet = {
  name: string;
  ws: WorkSheet;
  rows: number[]; // 그릴 행 번호(숨긴 행 제외, 상한 적용)
  cols: number[]; // 그릴 열 번호
  rowY: number[]; // rows[i]의 위쪽 y(표 기준 px)
  colX: number[]; // cols[j]의 왼쪽 x
  rowH: number[];
  colW: number[];
  width: number;
  height: number;
  span: Map<string, [number, number]>; // 병합 시작 칸 → [행 수, 열 수]
  skip: Set<string>; // 병합에 덮인 칸
  capped: boolean;
  el: HTMLDivElement;
  drawn: boolean;
};

const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

export const cellAt = (ws: WorkSheet, r: number, c: number): CellObject | undefined =>
  (ws['!data'] as CellObject[][] | undefined)?.[r]?.[c];

export const cellText = (cell: CellObject | undefined) => {
  if (!cell) return '';
  // 파일이 정한 표시 형식이 없고 값이 15자리 이하 정수면 풀로 쓴다.
  // SheetJS General 서식은 `9001011234568` 같은 긴 정수를 `9.00101E+12`로 줄인다.
  if (
    cell.t === 'n' && typeof cell.v === 'number' &&
    Number.isInteger(cell.v) && Math.abs(cell.v) < 1e15 &&
    (cell.z == null || cell.z === 'General')
  ) return String(cell.v);
  if (cell.w != null) return cell.w;
  if (cell.v == null) return '';
  return cell.v instanceof Date ? cell.v.toLocaleDateString('ko-KR') : String(cell.v);
};

function measure(name: string, ws: WorkSheet, el: HTMLDivElement): Sheet {
  const ref = ws['!ref'];
  const range = ref ? utils.decode_range(ref) : { s: { r: 0, c: 0 }, e: { r: -1, c: -1 } };
  const rowInfo = ws['!rows'] ?? [];
  const colInfo = ws['!cols'] ?? [];
  const rows: number[] = [];
  const cols: number[] = [];
  let capped = false;
  for (let r = range.s.r; r <= range.e.r; r++) {
    if (rowInfo[r]?.hidden) continue;
    if (rows.length >= ROW_CAP) { capped = true; break; }
    rows.push(r);
  }
  // 엑셀 화면처럼 빈 열을 조금 덧붙인다(적어도 A~H, 마지막 열 뒤 한 칸). 넘치는 글자가 들어갈 자리다.
  const lastCol = range.e.r >= range.s.r ? Math.max(range.e.c + 1, range.s.c + 7) : range.e.c;
  for (let c = range.s.c; c <= lastCol; c++) {
    if (colInfo[c]?.hidden) continue;
    if (cols.length >= COL_CAP) { capped = true; break; }
    cols.push(c);
  }
  const rowH = rows.map((r) => Math.max(ROW_H, Math.round(rowInfo[r]?.hpx ?? 0)));
  const colW = cols.map((c) => {
    const ci = colInfo[c];
    const w = ci?.wpx ?? (ci?.wch != null ? ci.wch * 7 + 5 : COL_W);
    return Math.max(24, Math.round(w));
  });
  const rowY: number[] = [];
  let y = HEAD_H;
  for (const h of rowH) { rowY.push(y); y += h; }
  const colX: number[] = [];
  let x = HEAD_W;
  for (const w of colW) { colX.push(x); x += w; }
  const span = new Map<string, [number, number]>();
  const skip = new Set<string>();
  const rowIdx = new Map(rows.map((r, i) => [r, i]));
  const colIdx = new Map(cols.map((c, i) => [c, i]));
  for (const m of ws['!merges'] ?? []) {
    // 숨김·상한으로 빠진 행·열을 빼고, 보이는 칸만 센다.
    let rs = 0, cs = 0, first: [number, number] | null = null;
    for (let r = m.s.r; r <= m.e.r; r++) {
      if (!rowIdx.has(r)) continue;
      rs++;
      cs = 0;
      for (let c = m.s.c; c <= m.e.c; c++) {
        if (!colIdx.has(c)) continue;
        cs++;
        if (!first) first = [r, c]; else skip.add(`${r},${c}`);
      }
    }
    if (first && (rs > 1 || cs > 1)) span.set(`${first[0]},${first[1]}`, [rs, cs]);
  }
  return { name, ws, rows, cols, rowY, colX, rowH, colW, width: x, height: y, span, skip, capped, el, drawn: false };
}

// 칸 사각형(표 기준 px). 병합 칸은 덮는 크기 전체.
export function cellRect(s: Sheet, i: number, j: number) {
  const sp = s.span.get(`${s.rows[i]},${s.cols[j]}`);
  const ie = i + (sp ? sp[0] : 1) - 1;
  const je = j + (sp ? sp[1] : 1) - 1;
  return { x: s.colX[j], y: s.rowY[i], w: s.colX[je] + s.colW[je] - s.colX[j], h: s.rowY[ie] + s.rowH[ie] - s.rowY[i] };
}

function tableHtml(s: Sheet): string {
  const parts: string[] = [`<table class="xlsx-table" style="width:${s.width}px"><colgroup><col style="width:${HEAD_W}px">`];
  for (const w of s.colW) parts.push(`<col style="width:${w}px">`);
  parts.push(`</colgroup><thead><tr style="height:${HEAD_H}px"><th class="xh-corner"></th>`);
  for (const c of s.cols) parts.push(`<th>${utils.encode_col(c)}</th>`);
  parts.push('</tr></thead><tbody>');
  s.rows.forEach((_, i) => parts.push(rowHtml(s, i)));
  parts.push('</tbody></table>');
  return parts.join('');
}

/** 표의 한 행(i는 그릴 행 순번). 고친 칸은 그 행만 다시 그린다(넘쳐 보이는 글자도 행 안에서 정해진다). */
export function rowHtml(s: Sheet, i: number): string {
  const r = s.rows[i];
  const parts: string[] = [`<tr style="height:${s.rowH[i]}px"><th>${r + 1}</th>`];
  s.cols.forEach((c, j) => {
    const k = `${r},${c}`;
    if (s.skip.has(k)) return;
    const cell = cellAt(s.ws, r, c);
    const sp = s.span.get(k);
    const st: string[] = [];
    const fill = (cell?.s as { patternType?: string; fgColor?: { rgb?: string } } | undefined);
    if (fill?.patternType === 'solid' && fill.fgColor?.rgb && /^[0-9a-f]{6}$/i.test(String(fill.fgColor.rgb).slice(-6))) st.push(`background:#${String(fill.fgColor.rgb).slice(-6)}`);
    if (sp) st.push('text-align:center');
    // 숫자는 넘치면 잘린 표시(…)로 보인다. 칸이 넓어지면 표시가 저절로 사라진다.
    else if (cell?.t === 'n' || cell?.t === 'd') st.push('text-align:right;text-overflow:ellipsis');
    const attr = (sp ? ` rowspan="${sp[0]}" colspan="${sp[1]}"` : '') + (st.length ? ` style="${st.join(';')}"` : '');
    const text = cellText(cell);
    // 엑셀처럼 왼쪽 정렬 글자는 오른쪽 빈칸까지 넘쳐 보인다(다음 글자 칸 앞까지만).
    let spill = 0;
    if (text && !sp && cell?.t !== 'n' && cell?.t !== 'd') {
      for (let n = j + 1; n < s.cols.length; n++) {
        const nk = `${r},${s.cols[n]}`;
        if (s.skip.has(nk) || s.span.has(nk) || cellText(cellAt(s.ws, r, s.cols[n]))) break;
        spill += s.colW[n];
      }
    }
    parts.push(spill
      ? `<td${attr} class="spill"><span style="width:${s.colW[j] + spill - 10}px">${esc(text)}</span></td>`
      : `<td${attr}>${esc(text)}</td>`);
  });
  parts.push('</tr>');
  return parts.join('');
}

export async function open(root: HTMLElement, bytes: Uint8Array, ui: OfficeUi): Promise<OfficeDoc> {
  const wb = read(bytes, { type: 'array', dense: true, cellStyles: true, cellDates: true });
  const meta = wb.Workbook?.Sheets ?? [];
  const names = wb.SheetNames.filter((_, i) => !meta[i]?.Hidden);
  if (!names.length) throw new Error(t("시트가 없어요"));
  await ui.loadStep(3, 0.96, 500, names.length);

  root.replaceChildren();
  root.classList.add('office-xlsx');
  root.dataset.scale = '1';
  const tabs = document.createElement('div');
  tabs.className = 'xlsx-tabs';
  tabs.setAttribute('role', 'tablist');
  tabs.hidden = names.length < 2;
  root.appendChild(tabs);
  const sheets = names.map((name, i) => {
    const el = document.createElement('div');
    el.className = 'page xlsx-sheet';
    el.dataset.page = String(i);
    el.hidden = i !== 0;
    root.appendChild(el);
    const s = measure(name, wb.Sheets[name], el);
    const e = !s.rows.length || !s.cols.length;
    el.style.width = `${e ? 240 : s.width}px`;
    el.style.height = `${e ? 68 : s.height}px`;
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'xlsx-tab';
    b.setAttribute('role', 'tab');
    b.textContent = name;
    b.addEventListener('click', () => void show(i));
    tabs.appendChild(b);
    return s;
  });
  // 표는 폭 맞춤 없이 배율 1에서 시작한다(fixed). 두 손가락·두 번 누르기로 키운다.
  const empty = (s: Sheet) => !s.rows.length || !s.cols.length;
  setSurface({
    count: () => sheets.length,
    el: (i) => sheets[i].el,
    size: (i): [number, number] => (empty(sheets[i]) ? [240, 68] : [sheets[i].width, sheets[i].height]),
    drawn: () => false,
    redraw: () => {},
    drop: () => {},
  }, 1, true);
  let active = -1;
  let toldCap = false;

  async function draw(s: Sheet) {
    if (s.drawn) return;
    s.drawn = true;
    const big = s.rows.length * s.cols.length > BIG;
    if (big) {
      const wait = document.createElement('div');
      wait.className = 'xlsx-wait';
      wait.textContent = t("시트를 그리는 중…");
      s.el.appendChild(wait);
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 0))));
      wait.remove();
    }
    if (!s.rows.length || !s.cols.length) {
      s.el.insertAdjacentHTML('afterbegin', `<p class="xlsx-empty">${t("빈 시트예요")}</p>`);
      return;
    }
    // 찾기 하이라이트(.find-hit)가 먼저 붙어 있을 수 있으니 표는 맨 앞에 넣는다.
    s.el.insertAdjacentHTML('afterbegin', tableHtml(s));
    applyZoom(s);
  }

  async function show(i: number) {
    if (i === active) return;
    active = i;
    sheets.forEach((s, k) => { s.el.hidden = k !== i; });
    tabs.querySelectorAll('.xlsx-tab').forEach((b, k) => {
      b.classList.toggle('on', k === i);
      b.setAttribute('aria-selected', String(k === i));
    });
    (tabs.children[i] as HTMLElement | undefined)?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    const s = sheets[i];
    await draw(s);
    if (s.capped && !toldCap) { toldCap = true; ui.toast(t("큰 시트라 앞부분({rows}행·{cols}열)만 보여요", { rows: ROW_CAP.toLocaleString(), cols: COL_CAP })); }
  }

  // 찾기 결과가 다른 시트에 있으면 그 시트로 옮긴다(office.ts가 보낸다).
  const onReveal = (e: Event) => { const p = (e as CustomEvent<number>).detail; if (sheets[p]) void show(p); };
  root.addEventListener('office-reveal', onReveal);

  await show(0);

  function search(q: string) {
    const needle = q.toLowerCase();
    const out: { page: number; rects: { x: number; y: number; w: number; h: number }[] }[] = [];
    if (!needle) return out;
    sheets.forEach((s, page) => {
      s.rows.forEach((r, i) => {
        s.cols.forEach((c, j) => {
          if (s.skip.has(`${r},${c}`)) return;
          const t = cellText(cellAt(s.ws, r, c));
          if (t && t.toLowerCase().includes(needle)) out.push({ page, rects: [cellRect(s, i, j)] });
        });
      });
    });
    return out;
  }

  // 인쇄: 시트마다 표를 넣고 용지(A4)는 브라우저가 나눈다. 폭이 넘치는 표는 용지 폭에 맞게 줄인다.
  async function printPages() {
    const PRINT_W = 718; // A4 세로(210mm)에서 여백 10mm씩 뺀 폭(96dpi px)
    const out: HTMLElement[] = [];
    for (const s of sheets) {
      if (!s.rows.length || !s.cols.length) continue;
      const page = document.createElement('div');
      page.className = 'print-page xlsx-print';
      const title = document.createElement('p');
      title.className = 'xlsx-print-title';
      title.textContent = s.name;
      const box = document.createElement('div');
      box.innerHTML = tableHtml(s);
      const z = Math.max(0.4, Math.min(1, PRINT_W / s.width));
      if (z < 1) box.style.zoom = String(z);
      page.append(title, box);
      out.push(page);
      await new Promise((r) => setTimeout(r, 0)); // 큰 통합 문서에서 화면이 멈추지 않게 숨을 돌린다.
    }
    return out;
  }

  // 확대: 표 상자 크기는 zoom.ts가 바꾸고(size × 배율), 표는 CSS zoom으로 같은 배율만큼 키운다.
  // 칸 위치 계산(찾기)은 배율 1의 표 px라 그대로 쓴다.
  function applyZoom(s: Sheet) {
    const t = s.el.querySelector<HTMLElement>('.xlsx-table, .xlsx-empty');
    if (t) t.style.zoom = String(ui.cssScale());
  }

  function relayout() {
    root.dataset.scale = String(ui.cssScale());
    for (const s of sheets) if (s.drawn) applyZoom(s);
  }

  function close() {
    root.removeEventListener('office-reveal', onReveal);
    tabs.remove();
    for (const s of sheets) s.el.remove();
    root.classList.remove('office-xlsx');
  }

  // 고친 칸의 행만 다시 그린다(그리지 않은 시트는 그릴 때 새 값으로 그려진다).
  function repaintRow(s: Sheet, i: number) {
    const tr = s.el.querySelector<HTMLTableElement>('.xlsx-table')?.tBodies[0]?.rows[i];
    if (!tr) return;
    const tmp = document.createElement('tbody');
    tmp.innerHTML = rowHtml(s, i);
    tr.replaceWith(tmp.firstElementChild!);
  }
  let edit: OfficeDoc['edit'];
  try {
    edit = createXlsxEdit(bytes, sheets, repaintRow, ui);
  } catch (e) {
    console.error('S0 xlsx edit prepare', e); // 고치기 없이 보기만 한다.
  }

  return { pages: sheets.length, search, printPages, relayout, close, edit };
}
