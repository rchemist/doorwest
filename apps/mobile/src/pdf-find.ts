// PDF 찾기: PDF.js 글자 조각에서 검색어를 찾아 쪽 좌표(배율 1, 왼쪽 위 원점, pt) 사각형으로 돌려준다.
// find.ts의 형식별 찾기(search)로 쓴다. 쪽 글자는 문서마다 한 번만 읽어 둔다(같은 문서의 다음 찾기는 바로 끝난다).
// PDF는 글자 사이 공백이 조각으로 따로 있거나 아예 없는 경우가 많아, 공백을 빼고 맞춘다("홍 길동"으로 "홍길동"도 찾는다).
// 대소문자는 가리지 않는다(HWP 찾기와 같다). 조각 안 글자 위치는 글자 폭 어림의 비율로 잡는다(한글·영문·공백 폭 차이).
import type { PDFDocumentProxy } from 'pdfjs-dist';
import { pieceText } from './reader-pdf.ts';

/** 쪽 좌표의 글자 조각 하나. y는 바닥선, h는 글자 높이. */
export type FindSpan = { str: string; left: number; right: number; y: number; h: number };
export type FindRect = { x: number; y: number; w: number; h: number };

// 공백을 뺀 소문자 글자와, 그 글자가 속한 조각·조각 안 순번.
type Packed = { text: string; span: number[]; at: number[] };

function pack(spans: FindSpan[]): Packed {
  let text = '';
  const span: number[] = [];
  const at: number[] = [];
  spans.forEach((s, si) => {
    const chars = [...s.str];
    chars.forEach((c, ci) => {
      if (/\s/u.test(c)) return;
      const low = c.toLowerCase();
      // toLowerCase가 글자 수를 늘리는 드문 경우도 같은 자리로 남긴다.
      for (let k = 0; k < low.length; k++) { span.push(si); at.push(ci); }
      text += low;
    });
  });
  return { text, span, at };
}

// 글자 폭 어림(전각 1). 한글·한자·가나·전각 기호는 1, 공백은 0.3, 그 밖(영문·숫자·문장부호)은 0.55.
// 한 조각에 "이용 동의서 (합성)"처럼 섞이면 글자 수 비율보다 이쪽이 자리가 맞는다.
const WIDE = /[\u1100-\u11ff\u2e80-\u9fff\uac00-\ud7af\uf900-\ufaff\uff00-\uff60\uffe0-\uffe6]/u;
const charWidth = (c: string) => (WIDE.test(c) ? 1 : /\s/u.test(c) ? 0.3 : 0.55);

/** 조각 글자들의 누적 폭(길이 n+1, cum[i]는 i번째 글자 앞까지). */
function widths(str: string): number[] {
  const cum = [0];
  for (const c of str) cum.push(cum[cum.length - 1] + charWidth(c));
  return cum;
}

const norm = (q: string) => q.replace(/\s+/gu, '').toLowerCase();

/** 한 쪽의 조각에서 검색어를 찾는다. 히트마다 조각별 사각형 목록(여러 조각·줄에 걸치면 여럿). */
export function findInSpans(spans: FindSpan[], query: string, packed: Packed = pack(spans)): FindRect[][] {
  const q = norm(query);
  if (!q) return [];
  const out: FindRect[][] = [];
  let from = 0;
  for (;;) {
    const i = packed.text.indexOf(q, from);
    if (i < 0) break;
    from = i + q.length; // 겹치는 히트는 세지 않는다(다음 히트는 이 히트 뒤부터)
    const rects: FindRect[] = [];
    // 같은 조각에 든 글자를 한 사각형으로 묶는다.
    let k = i;
    while (k < i + q.length) {
      const si = packed.span[k];
      let lo = packed.at[k], hi = lo;
      while (k < i + q.length && packed.span[k] === si) { hi = packed.at[k]; k++; }
      const s = spans[si];
      const cum = widths(s.str);
      const total = cum[cum.length - 1] || 1;
      const w = s.right - s.left;
      const x0 = s.left + (cum[lo] / total) * w;
      const x1 = s.left + (cum[hi + 1] / total) * w;
      rects.push({ x: x0, y: s.y - s.h * 1.05, w: Math.max(1, x1 - x0), h: s.h * 1.3 });
    }
    out.push(rects);
  }
  return out;
}

type PageIndex = { spans: FindSpan[]; packed: Packed };

// 문서별 쪽 글자 색인. 문서가 바뀌면(다시 읽기 포함) PDFDocumentProxy가 바뀌어 새로 만든다.
const cache = new WeakMap<PDFDocumentProxy, Promise<PageIndex[]>>();

async function readPage(pdf: PDFDocumentProxy, n: number): Promise<PageIndex> {
  try {
    const page = await pdf.getPage(n);
    const vp = page.getViewport({ scale: 1 });
    const tc = await page.getTextContent();
    const spans: FindSpan[] = [];
    for (const raw of tc.items as unknown[]) {
      const it = raw as Partial<{ str: unknown; width: unknown; height: unknown; transform: unknown }> | null;
      if (!it || typeof it.str !== 'string' || !it.str) continue;
      if (typeof it.width !== 'number' || typeof it.height !== 'number' || !Array.isArray(it.transform)) continue;
      const [x1, y1] = vp.convertToViewportPoint(it.transform[4], it.transform[5]);
      const [x2, y2] = vp.convertToViewportPoint(it.transform[4] + it.width, it.transform[5]);
      spans.push({ str: pieceText(it.str), left: Math.min(x1, x2), right: Math.max(x1, x2), y: Math.max(y1, y2), h: Math.max(1, it.height) });
    }
    return { spans, packed: pack(spans) };
  } catch (e) {
    // 글자 추출이 깨진 쪽은 로그를 남기고 비운다(조용히 빈 결과가 되지 않게).
    console.log(`S0 pdf find page failed page=${n} err=${String((e as Error)?.message ?? e).slice(0, 160)}`);
    return { spans: [], packed: pack([]) }; // 글자를 못 읽는 쪽은 비운다(다른 쪽 찾기는 계속)
  }
}

function indexOf(pdf: PDFDocumentProxy): Promise<PageIndex[]> {
  let p = cache.get(pdf);
  if (!p) {
    p = (async () => {
      const out: PageIndex[] = [];
      for (let n = 1; n <= pdf.numPages; n++) out.push(await readPage(pdf, n));
      return out;
    })();
    p.catch(() => cache.delete(pdf));
    cache.set(pdf, p);
  }
  return p;
}

/** 문서 전체에서 찾는다. find.ts의 형식별 찾기 모양(page는 0부터, 사각형은 배율 1의 쪽 좌표). */
export async function searchPdf(pdf: PDFDocumentProxy, query: string): Promise<{ page: number; rects: FindRect[] }[]> {
  const pages = await indexOf(pdf);
  const out: { page: number; rects: FindRect[] }[] = [];
  pages.forEach((pg, page) => {
    for (const rects of findInSpans(pg.spans, query, pg.packed)) out.push({ page, rects });
  });
  return out;
}

/**
 * 여는 중인 PDF를 기다렸다가 찾는다(D1). 문서가 바뀌는 사이(로딩 카드·암호 묻기 등)
 * pdf가 잠깐 비어 있어도 바로 "없음"을 굳히지 않고, 준비되면 같은 검색어로 찾는다.
 * find.ts가 새 찾기·닫기를 맡기면 기다리던 쪽은 버려진다. 제한 안에 준비되지 않으면 빈 결과를 돌려준다.
 */
export async function searchPdfWhenReady(
  getPdf: () => PDFDocumentProxy | null, query: string, tries = 50,
): Promise<{ page: number; rects: FindRect[] }[]> {
  for (let i = 0; i < tries; i++) {
    const pdf = getPdf();
    if (pdf) return searchPdf(pdf, query);
    await new Promise((r) => setTimeout(r, 100));
  }
  return [];
}
