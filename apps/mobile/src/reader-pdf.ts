// 읽기 모드의 PDF 구조 뽑기(베타): PDF.js 글자 조각을 줄 → 문단으로 묶어 읽기 모델로 만든다.
// 글만 담는다(그림·표 모양은 없다). 다단·표가 있는 쪽은 읽는 순서가 틀릴 수 있다(품질 한계) — 화면에 베타 안내를 늘 보인다.
// 순번(ord) = 쪽 번호(0부터)라 쪽 위치는 정확히 유지된다. 쪽 단위로 지연 추출한다.
// 순수 함수(groupPage)는 node 시험(fixtures/reader-pdf.test.mjs)이 합성 조각 배열로 본다.
import { baseSize, cleanText, scaleFor } from './reader-model.ts';
import { t } from './i18n.ts';
import type { Align, Block, ReadSource } from './reader-model.ts';

/** 글자 조각 하나(PDF 쪽 좌표: 왼쪽 아래가 원점, y는 위로 커진다). x·y는 조각 왼쪽 아래, w는 폭, h는 글자 높이. */
export type Piece = { str: string; x: number; y: number; w: number; h: number };

export const BETA_NOTE = t("PDF는 글만 모아 보여 드려요. 그림과 표 모양은 원래 화면에서 볼 수 있어요.");
/** 글자(공백 뺀)가 이 수보다 적은 쪽은 "그림 쪽"으로 본다. */
export const MIN_CHARS = 8;
const CHUNK_PAGES = 2;

type Line = { text: string; x0: number; x1: number; y: number; h: number };

/** PDF.js 조각 글을 사람이 읽는 글로: 제어 문자·사용자 정의·미할당·대체 문자는 공백으로 바꾼다.
 *  Chrome(Skia)이 Apple SD Gothic Neo 등으로 만든 PDF는 공백을 U+0001로 적어 두어, 그대로 두면
 *  띄어쓰기가 사라지거나(읽기 화면) 상자 글자(⊠)로 보인다(AI에게 보낼 글). */
export function pieceText(str: string): string {
  return str.replace(/[\p{Cc}\p{Co}\p{Cn}\p{Cs}\uFFFD]/gu, ' ');
}

/** 조각들을 줄로: 흐름(그려진) 순서를 지키되, 세로로 반 글자 넘게 움직이거나 가로로 한참 되돌아가면 새 줄. 같은 줄의 가로 틈이 벌어지면 공백. */
export function groupLines(pieces: Piece[]): Line[] {
  const lines: Line[] = [];
  let cur: Line | null = null;
  let end = 0;
  for (const p of pieces) {
    if (!p.str) continue;
    const blank = !p.str.trim();
    const h = p.h > 0 ? p.h : 10;
    const sameLine = !!cur && Math.abs(p.y - cur.y) <= Math.max(cur.h, h) * 0.5 && p.x >= end - Math.max(cur.h, h) * 1.5;
    if (blank && !sameLine) continue;
    if (!cur || !sameLine) {
      cur = { text: '', x0: p.x, x1: p.x, y: p.y, h };
      lines.push(cur);
      end = p.x;
    }
    const gap = p.x - end;
    const needSpace = cur.text !== '' && !/\s$/.test(cur.text) && !/^\s/.test(p.str) && gap > h * 0.18;
    if (needSpace) cur.text += ' ';
    cur.text += p.str;
    end = Math.max(end, p.x + p.w);
    cur.x1 = Math.max(cur.x1, end);
    cur.h = Math.max(cur.h, h);
  }
  for (const l of lines) l.text = l.text.replace(/\s+/g, ' ').trim();
  return lines.filter((l) => l.text);
}

/** 줄들을 문단으로: 줄 간격이 줄 높이의 2.2배 안이고(웹에서 만든 PDF는 줄 간격이 1.8배 안팎이고 문단 사이는 2.6배 넘게 벌어진다), 앞 줄이 단(쪽 오른쪽 끝)까지 차 있고, 들여쓰기·글자 크기 바뀜이 없으면 같은 문단. */
export function groupParas(lines: Line[], pageW: number): { text: string; h: number; align: Align }[] {
  const right = lines.reduce((m, l) => Math.max(m, l.x1), 0);
  const left = lines.length ? Math.min(...lines.map((l) => l.x0)) : 0;
  const colW = Math.max(1, right - left);
  const out: { text: string; h: number; align: Align }[] = [];
  let prev: Line | null = null;
  let acc: { parts: string[]; h: number; lines: Line[] } | null = null;
  const flush = () => {
    if (!acc) return;
    const first = acc.lines[0];
    let align: Align = 'left';
    if (acc.lines.length === 1) {
      const mid = (first.x0 + first.x1) / 2;
      const w = first.x1 - first.x0;
      if (pageW > 0 && Math.abs(mid - pageW / 2) < pageW * 0.03 && w < pageW * 0.7 && first.x0 > pageW * 0.12) align = 'center';
    }
    out.push({ text: acc.parts.join(' '), h: acc.h, align });
    acc = null;
  };
  for (const l of lines) {
    const join = !!prev && !!acc
      && prev.y - l.y > 0 && prev.y - l.y <= Math.max(prev.h, l.h) * 2.2
      && Math.abs(prev.h - l.h) <= Math.max(prev.h, l.h) * 0.2
      && l.x0 - prev.x0 <= l.h * 0.9 // 새 줄이 들여쓰면 새 문단
      && prev.x1 >= left + colW * 0.82 // 앞 줄이 중간에서 끝났으면 문단 끝
      && l.x0 >= prev.x0 - l.h * 2;
    if (!join) { flush(); acc = { parts: [], h: 0, lines: [] }; }
    acc!.parts.push(l.text);
    acc!.h = Math.max(acc!.h, l.h);
    acc!.lines.push(l);
    prev = l;
  }
  flush();
  return out;
}

/** 문단들의 기준 글자 높이: 글자 수로 무게를 둔 가운데 값(짧은 제목이 기준을 끌어올리지 않게). 글이 너무 적으면 undefined. */
export function weightedBase(paras: { text: string; h: number }[]): number | undefined {
  const total = paras.reduce((n, p) => n + p.text.length, 0);
  if (total < 40) return undefined;
  let acc = 0;
  for (const p of [...paras].sort((a, b) => a.h - b.h)) { acc += p.text.length; if (acc * 2 >= total) return p.h; }
  return undefined;
}

/** 쪽 하나의 조각들 → 문단 블록들(ord는 쪽 번호). base는 문서 기준 글자 높이(없으면 이 쪽의 가운데 값). */
export function groupPage(pieces: Piece[], pageW: number, ord: number, base?: number): Block[] {
  const paras = groupParas(groupLines(pieces), pageW);
  const b = base ?? weightedBase(paras) ?? baseSize(paras.map((p) => p.h));
  return paras.map((p) => ({ kind: 'para' as const, ord, text: cleanText(p.text), scale: scaleFor(p.h, b), bold: false, align: p.align }));
}

/** 이 조각들의 글자 수(공백 뺀) */
export const charCount = (pieces: Piece[]) => pieces.reduce((n, p) => n + p.str.replace(/\s/g, '').length, 0);

// PDF.js에서 필요한 부분만(시험에서 가짜로 대신하기 쉽게)
export type PdfLike = {
  numPages: number;
  getPage(n: number): Promise<{
    getTextContent(): Promise<{ items: unknown[] }>;
    view?: number[];
  }>;
};

async function piecesOf(pdf: PdfLike, pageIdx: number): Promise<{ pieces: Piece[]; w: number }> {
  try {
    const page = await pdf.getPage(pageIdx + 1);
    const tc = await page.getTextContent();
    const out: Piece[] = [];
    for (const raw of tc.items as unknown[]) {
      const it = raw as Partial<{ str: unknown; width: unknown; height: unknown; transform: unknown }> | null;
      if (!it || typeof it.str !== 'string' || !Array.isArray(it.transform)) continue;
      const x = Number(it.transform[4]);
      const y = Number(it.transform[5]);
      if (!Number.isFinite(x) || !Number.isFinite(y)) continue;
      const h = typeof it.height === 'number' && it.height > 0 ? it.height : Math.abs(Number(it.transform[3])) || 10;
      out.push({ str: pieceText(it.str), x, y, w: typeof it.width === 'number' ? it.width : 0, h });
    }
    const v = page.view;
    return { pieces: out, w: v && v.length >= 4 ? v[2] - v[0] : out.reduce((m, p) => Math.max(m, p.x + p.w), 0) };
  } catch {
    return { pieces: [], w: 0 }; // 못 읽는 쪽은 건너뛴다
  }
}

/** 글자가 거의 없는 PDF(스캔 그림)인가: 앞·가운데·끝 쪽을 살펴 글자가 하나도 충분치 않으면 true. */
export async function isImageOnly(pdf: PdfLike): Promise<boolean> {
  const n = pdf.numPages;
  const probe = [...new Set([0, Math.floor(n / 2), n - 1].filter((i) => i >= 0 && i < n))];
  for (const i of probe) if (charCount((await piecesOf(pdf, i)).pieces) >= MIN_CHARS) return false;
  return true;
}

export function openPdfSource(pdf: PdfLike): ReadSource {
  let base: number | undefined; // 문서 기준 글자 높이: 처음 읽은 쪽들로 정해 두고 계속 쓴다(쪽마다 달라지지 않게)
  return {
    count: pdf.numPages,
    chunk: CHUNK_PAGES,
    note: BETA_NOTE,
    async extract(from, to) {
      const out: Block[] = [];
      for (let i = Math.max(0, from); i < Math.min(pdf.numPages, to); i++) {
        const { pieces, w } = await piecesOf(pdf, i);
        if (base === undefined) {
          base = weightedBase(groupParas(groupLines(pieces), w));
        }
        out.push(...groupPage(pieces, w, i, base));
      }
      return out;
    },
    pageOf: (ord) => Math.max(0, Math.min(pdf.numPages - 1, ord)),
    ordOfPage: (page) => Math.max(0, Math.min(pdf.numPages - 1, page)),
    dispose() {},
  };
}
