// 읽기 모드의 읽기 모델과 HTML 만들기. DOM·엔진과 무관한 순수 함수라 node 시험이 바로 읽는다.
// 엔진에서 뽑는 쪽은 reader-hwp.ts, 화면·자리 유지는 reader.ts가 맡는다.
// 읽기 모델 = 문서 순서의 블록 목록: 문단(글·크기 배수·굵기·정렬), 표(칸 격자), 그림(주소).
// 글자 크기는 기준 크기(--rd-size) × 문단 배수로 정해, 사용자가 키우면 문서의 제목·본문 비율이 그대로 커진다.

import { t } from './i18n.ts';

export type Align = 'left' | 'center' | 'right';
export type Cell = { row: number; col: number; rowSpan: number; colSpan: number; text: string };
export type Block =
  | { kind: 'para'; ord: number; text: string; scale: number; bold: boolean; align: Align }
  | { kind: 'table'; ord: number; rows: number; cols: number; cells: Cell[] }
  | { kind: 'image'; ord: number; src: string };

/** 읽기 화면이 읽는 문서 소스(형식별: reader-hwp·reader-docx·reader-pdf). 순번(ord)이 위치의 단위이고 쪽과 서로 바꾼다. */
export type ReadSource = {
  /** 순번의 개수(HWP·DOCX는 문단·표 수, PDF는 쪽 수) */
  count: number;
  /** 한 덩어리의 순번 수(기본 16). 한 순번이 무거운 형식(PDF)은 작게 */
  chunk?: number;
  /** 화면 위에 늘 보여 줄 안내(PDF 베타). 없으면 숨김 */
  note?: string;
  /** [from, to) 순번의 블록들 */
  extract(from: number, to: number): Block[] | Promise<Block[]>;
  /** 순번이 놓인 쪽(0부터) */
  pageOf(ord: number): number;
  /** 그 쪽에서 시작하는 첫 순번 */
  ordOfPage(page: number): number;
  dispose(): void;
};

/** 글자 크기 단계(px). 어르신 기준 16px 이상이 바닥이다. */
export const READ_SIZES = [16, 18, 20, 24, 28, 34];
export const READ_SIZE_DEFAULT = 1;
export const clampSizeIdx = (i: number) => (Number.isFinite(i) ? Math.max(0, Math.min(READ_SIZES.length - 1, Math.round(i))) : READ_SIZE_DEFAULT);

/** 문단 글자 크기(pt)를 문서 기준 크기로 나눈 배수. 본문보다 작게는 하지 않고(16px 바닥), 제목은 최대 1.8배. */
export function scaleFor(sizePt: number, basePt: number): number {
  if (!(sizePt > 0) || !(basePt > 0)) return 1;
  const k = Math.max(1, Math.min(1.8, sizePt / basePt));
  return Math.round(k * 20) / 20;
}

/** 문서 기준 글자 크기: 글자 있는 문단들의 크기(pt)의 가운데 값. 없으면 10pt. */
export function baseSize(sizes: number[]): number {
  const s = sizes.filter((n) => n > 0).sort((a, b) => a - b);
  return s.length ? s[Math.floor(s.length / 2)] : 10;
}

export const escapeHtml = (t: string) =>
  t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

// 엔진 글에서 눈에 안 보이는 제어 글자를 걷는다(줄바꿈·탭은 둔다).
export const cleanText = (t: string) => t.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f￼]/g, '');

const lines = (t: string) => escapeHtml(t).replace(/\r\n?|\n/g, '<br>').replace(/\t/g, '&emsp;');

// ── 표 ────────────────────────────────────────────────────

export type TableMode = 'list' | 'header' | 'wide';

const blank = (t: string) => t.trim() === '';

/**
 * 표를 어떻게 보일지: 폭 안에 들어가는 작은 표는 줄 목록('list': 칸 이름: 값), 첫 줄이 머리인 긴 목록은 줄마다 카드('header'),
 * 열이 많은 표는 가로로 밀어 보는 카드('wide'). 열 수로만 정한다(칸 폭은 문서 폭 기준이라 폰에선 뜻이 없다).
 */
export function tableMode(t: { rows: number; cols: number; cells: Cell[] }): TableMode {
  if (t.cols >= 5) return 'wide';
  if (t.cols >= 3 && t.rows >= 5) {
    const first = t.cells.filter((c) => c.row === 0);
    const body = t.cells.filter((c) => c.row > 0);
    const simple = t.cells.every((c) => c.rowSpan === 1 && c.colSpan === 1);
    const head = first.length === t.cols && first.every((c) => !blank(c.text) && c.text.trim().length <= 10);
    const filled = body.length > 0 && body.filter((c) => !blank(c.text)).length / body.length >= 0.7;
    if (simple && head && filled) return 'header';
  }
  return 'list';
}

const rowsOf = (cells: Cell[]): Cell[][] => {
  const byRow = new Map<number, Cell[]>();
  for (const c of cells) (byRow.get(c.row) ?? byRow.set(c.row, []).get(c.row)!).push(c);
  return [...byRow.keys()].sort((a, b) => a - b).map((r) => byRow.get(r)!.sort((a, b) => a.col - b.col));
};

const valueHtml = (v: string) => (blank(v) ? `<dd class="rd-empty">${t("비어 있음")}</dd>` : `<dd>${lines(v.trim())}</dd>`);

// ── 읽어 주기: 읽을 단위 ─────────────────────────────
// 읽는 단위(소리 내어 읽고 배경을 칠하는 덩어리)마다 HTML 요소에 data-u를 달고, 같은 순서로 읽을 글을 `u`에 쌓는다.
// 화면(reader-speak.ts)은 data-u 요소와 이 글을 짝지어 쓴다. 글이 없는 단위(빈 칸·그림)는 data-u도 글도 만들지 않는다.
export type Say = string[];
/** 소리 내어 읽기 좋게 다듬는다: 줄바꿈·연속 공백을 한 칸으로. */
export const sayText = (t: string) => cleanText(t).replace(/\s+/g, ' ').trim();
const unit = (u: Say | undefined, text: string): string => {
  const t = sayText(text);
  if (!u || !t) return '';
  u.push(t);
  return ' data-u';
};
const pairSay = (label: string, value: string) => {
  const l = sayText(label);
  const v = sayText(value);
  if (!l && !v) return '';
  return l ? `${l}, ${v || t("비어 있음")}` : v;
};
const pairHtml = (label: string, value: string, u?: Say) =>
  `<div class="rd-row"${unit(u, pairSay(label, value))}><dt>${blank(label) ? '&nbsp;' : lines(label.trim())}</dt>${valueHtml(value)}</div>`;

// 줄 목록: 줄마다 (칸, 다음 칸)을 이름·값으로 짝짓는다. 첫 칸이 여러 줄에 걸친 묶음 이름이면 작은 제목으로 따로 둔다.
function listHtml(cells: Cell[], u?: Say): string {
  let out = '';
  for (const row of rowsOf(cells)) {
    let rest = row;
    if (rest.length > 1 && rest[0].rowSpan > 1 && !blank(rest[0].text)) {
      out += `<div class="rd-group"${unit(u, rest[0].text)}>${lines(rest[0].text.trim())}</div>`;
      rest = rest.slice(1);
    }
    if (rest.length === 1) {
      const c = rest[0];
      if (!blank(c.text)) out += `<div class="rd-row"${unit(u, c.text)}><dd class="rd-full">${lines(c.text.trim())}</dd></div>`;
      continue;
    }
    for (let i = 0; i < rest.length; i += 2) {
      if (i + 1 < rest.length) out += pairHtml(rest[i].text, rest[i + 1].text, u);
      else if (!blank(rest[i].text)) out += `<div class="rd-row"${unit(u, rest[i].text)}><dd class="rd-full">${lines(rest[i].text.trim())}</dd></div>`;
    }
  }
  return out;
}

// 머리 있는 긴 목록: 줄 하나가 카드, 첫 칸이 제목, 나머지는 "머리: 값". 읽을 때는 카드 하나가 한 단위(제목. 머리, 값. …).
function headerHtml(cells: Cell[], u?: Say): string {
  const rows = rowsOf(cells);
  const head = rows[0].map((c) => c.text.trim());
  let out = '';
  for (const row of rows.slice(1)) {
    const parts = [sayText(row[0].text)];
    for (let i = 1; i < row.length; i++) parts.push(pairSay(head[i] ?? '', row[i].text));
    out += `<div class="rd-item"${unit(u, parts.filter(Boolean).join('. '))}><div class="rd-item-title">${lines(row[0].text.trim() || '·')}</div>`;
    for (let i = 1; i < row.length; i++) out += pairHtml(head[i] ?? '', row[i].text);
    out += '</div>';
  }
  return out;
}

// 넓은 표: 칸 병합을 살린 진짜 표를 가로로 밀어 보는 카드에 담는다. 읽을 때는 행 하나가 한 단위(칸을 쉼표로 이어서).
function wideHtml(cells: Cell[], u?: Say): string {
  const rows = rowsOf(cells);
  let out = '<table>';
  rows.forEach((row, r) => {
    out += `<tr${unit(u, row.map((c) => sayText(c.text)).filter(Boolean).join(', '))}>`;
    for (const c of row) {
      const tag = r === 0 ? 'th' : 'td';
      const sp = `${c.rowSpan > 1 ? ` rowspan="${c.rowSpan}"` : ''}${c.colSpan > 1 ? ` colspan="${c.colSpan}"` : ''}`;
      out += `<${tag}${sp}>${lines(c.text.trim())}</${tag}>`;
    }
    out += '</tr>';
  });
  return `${out}</table>`;
}

function tableRender(b: Extract<Block, { kind: 'table' }>, u?: Say): string {
  const cells = b.cells;
  if (!cells.some((c) => !blank(c.text))) return ''; // 글이 하나도 없는 표(모양만 있는 틀)는 건너뛴다.
  // 칸 하나짜리 표(상자 틀)는 글 카드로.
  if (cells.length === 1) return `<p class="rd-p rd-box" data-ord="${b.ord}"${unit(u, cells[0].text)}>${lines(cells[0].text.trim())}</p>`;
  const mode = tableMode(b);
  if (mode === 'wide') {
    return `<section class="rd-table rd-wide" data-ord="${b.ord}" aria-label="${t("표")}"><div class="rd-xscroll" tabindex="0" role="region" aria-label="${t("표, 좌우로 밀어서 보세요")}">${wideHtml(cells, u)}</div><p class="rd-hint" aria-hidden="true"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 18l-6-6 6-6"/></svg><span>${t("좌우로 밀어 보세요")}</span><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg></p></section>`;
  }
  const inner = mode === 'header' ? headerHtml(cells, u) : `<dl class="rd-rows">${listHtml(cells, u)}</dl>`;
  return `<section class="rd-table rd-${mode}" data-ord="${b.ord}" role="group" aria-label="${t("표")}">${inner}</section>`;
}

export const tableHtml = (b: Extract<Block, { kind: 'table' }>): string => tableRender(b);

// ── 문단·그림 ──────────────────────────────────────────────

export function paraHtml(b: Extract<Block, { kind: 'para' }>, u?: Say): string {
  if (blank(b.text)) return '';
  const cls = `rd-p${b.bold ? ' rd-b' : ''}${b.align !== 'left' ? ` rd-${b.align}` : ''}${b.scale > 1.2 ? ' rd-h' : ''}`;
  const style = b.scale !== 1 ? ` style="--k:${b.scale}"` : '';
  return `<p class="${cls}" data-ord="${b.ord}"${style}${unit(u, b.text)}>${lines(b.text.trim())}</p>`;
}

export function imageHtml(b: Extract<Block, { kind: 'image' }>): string {
  return `<figure class="rd-fig" data-ord="${b.ord}"><img src="${escapeHtml(b.src)}" alt="${t("문서 속 그림")}" decoding="async"></figure>`;
}

export function blockHtml(b: Block): string {
  return b.kind === 'para' ? paraHtml(b) : b.kind === 'table' ? tableHtml(b) : imageHtml(b);
}

export const blocksHtml = (blocks: Block[]) => blocks.map(blockHtml).join('');

/** 블록들의 HTML과 읽을 단위들(HTML 안 data-u 요소와 같은 순서·같은 개수). 읽어 주기가 쓴다. */
export function blocksRender(blocks: Block[]): { html: string; say: Say } {
  const say: Say = [];
  const html = blocks.map((b) => (b.kind === 'para' ? paraHtml(b, say) : b.kind === 'table' ? tableRender(b, say) : imageHtml(b))).join('');
  return { html, say };
}

/** 읽을 글 하나를 한 번에 맡길 만큼(글자 수)으로 문장 끝에서 나눈다. 짧으면 그대로 한 조각. */
export function splitSay(text: string, max = 600): string[] {
  const out: string[] = [];
  let rest = text.trim();
  while (rest.length > max) {
    const win = rest.slice(0, max);
    let cut = Math.max(...['. ', '? ', '! ', '。', '다. ', '요. ', '; ', ', ', ' '].map((m) => { const i = win.lastIndexOf(m); return i < 0 ? -1 : i + m.length; }));
    if (cut < max / 3) cut = max;
    out.push(rest.slice(0, cut).trim());
    rest = rest.slice(cut).trim();
  }
  if (rest) out.push(rest);
  return out;
}

/** 읽기 화면의 글(스크린 리더·시험용): 블록들의 글을 줄바꿈으로 이은 것. */
export function blocksText(blocks: Block[]): string {
  const out: string[] = [];
  for (const b of blocks) {
    if (b.kind === 'para') out.push(b.text);
    else if (b.kind === 'table') for (const c of b.cells) out.push(c.text);
  }
  return out.join('\n');
}
