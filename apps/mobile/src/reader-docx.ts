// 읽기 모드의 DOCX 구조 뽑기: word/document.xml(과 styles.xml)의 문단·표·그림을 읽기 모델로 만든다.
// DOM 없이 글자로 읽는 작은 XML 읽개를 써서 node 시험이 그대로 불러 쓴다(브라우저의 DOMParser에 기대지 않는다).
// 쪽 맞춤: docx-preview가 쪽을 나누는 표식(lastRenderedPageBreak·쪽 나눔 br·pageBreakBefore·다음 쪽 구역 끝)을 같은 규칙으로 세어
// 블록마다 쪽 번호를 단다. 그려진 쪽 수를 넘지 않게 맞춘다(근사: 문단이 쪽 사이에 걸치면 시작한 쪽).
// 순번(ord)은 본문 맨 윗단의 문단·표 하나하나다. 머리말·꼬리말·각주·텍스트 상자는 담지 않는다(품질 한계).
import { baseSize, cleanText, scaleFor } from './reader-model.ts';
import type { Align, Block, Cell, ReadSource } from './reader-model.ts';

// ── 작은 XML 읽개 ─────────────────────────────────────────

export type XNode = { n: string; a: Record<string, string>; c: XNode[]; t: string };

const ENT: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" };
const unent = (s: string) => s.replace(/&(#x[0-9a-fA-F]+|#\d+|[a-z]+);/g, (m, e: string) => {
  if (e[0] === '#') { const cp = e[1] === 'x' ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10); return Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : ''; }
  return ENT[e] ?? m;
});
const local = (name: string) => name.slice(name.indexOf(':') + 1);

/** XML 글을 요소 나무로. 이름·속성의 접두어는 뗀다(w:val → val). 글자 노드는 부모의 t에 이어 붙는다. */
export function parseXml(src: string): XNode {
  const root: XNode = { n: '#root', a: {}, c: [], t: '' };
  const stack: XNode[] = [root];
  const re = /<!--[\s\S]*?-->|<!\[CDATA\[([\s\S]*?)\]\]>|<\?[\s\S]*?\?>|<!DOCTYPE[^>]*>|<(\/?)([^\s/>]+)((?:[^>"']|"[^"]*"|'[^']*')*?)(\/?)>|([^<]+)/g;
  for (let m = re.exec(src); m; m = re.exec(src)) {
    const top = stack[stack.length - 1];
    if (m[1] !== undefined) top.t += m[1];
    else if (m[6] !== undefined) top.t += unent(m[6]);
    else if (m[3] !== undefined) {
      if (m[2] === '/') { if (stack.length > 1) stack.pop(); continue; }
      const node: XNode = { n: local(m[3]), a: {}, c: [], t: '' };
      for (const am of m[4].matchAll(/([^\s=]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)) node.a[local(am[1])] = unent(am[2] ?? am[3] ?? '');
      top.c.push(node);
      if (m[5] !== '/') stack.push(node);
    }
  }
  return root;
}

const kid = (x: XNode | undefined, n: string) => x?.c.find((k) => k.n === n);
const kids = (x: XNode | undefined, n: string) => x?.c.filter((k) => k.n === n) ?? [];
/** 켜고 끄는 속성(굵게 등): 요소가 있고 val이 0·false·off가 아니면 켜짐 */
const onOf = (x: XNode | undefined) => !!x && !/^(0|false|off|none)$/i.test(x.a.val ?? '');

// ── 스타일 ────────────────────────────────────────────────

type Look = { pt?: number; bold?: boolean; align?: Align };
type Styles = { byId: Map<string, { based?: string; look: Look }>; def: Look };

function alignOf(v: string | undefined): Align | undefined {
  if (!v) return undefined;
  return v === 'center' ? 'center' : v === 'right' || v === 'end' ? 'right' : 'left';
}
function lookOf(rPr: XNode | undefined, pPr: XNode | undefined): Look {
  const sz = Number(kid(rPr, 'sz')?.a.val);
  return {
    pt: sz > 0 ? sz / 2 : undefined,
    bold: kid(rPr, 'b') ? onOf(kid(rPr, 'b')) : undefined,
    align: alignOf(kid(pPr, 'jc')?.a.val),
  };
}

function readStyles(xml: string | null | undefined): Styles {
  const out: Styles = { byId: new Map(), def: {} };
  if (!xml) return out;
  const root = kid(parseXml(xml), 'styles');
  const dd = kid(root, 'docDefaults');
  out.def = lookOf(kid(kid(dd, 'rPrDefault'), 'rPr'), undefined);
  for (const s of kids(root, 'style')) {
    if (s.a.type && s.a.type !== 'paragraph') continue;
    const id = s.a.styleId;
    if (id) out.byId.set(id, { based: kid(s, 'basedOn')?.a.val, look: lookOf(kid(s, 'rPr'), kid(s, 'pPr')) });
  }
  return out;
}

/** 스타일 상속(basedOn)을 따라 합친 모양 */
function styleLook(st: Styles, id: string | undefined): Look {
  const chain: Look[] = [];
  for (let cur = id, i = 0; cur && i < 12; i++) {
    const s = st.byId.get(cur);
    if (!s) break;
    chain.push(s.look);
    cur = s.based;
  }
  const out: Look = { ...st.def };
  for (const l of chain.reverse()) {
    if (l.pt !== undefined) out.pt = l.pt;
    if (l.bold !== undefined) out.bold = l.bold;
    if (l.align !== undefined) out.align = l.align;
  }
  return out;
}

// ── 본문 ──────────────────────────────────────────────────

export type DocxRead = {
  blocks: Block[];
  /** 순번 → 쪽(0부터). 길이 = count */
  pages: number[];
  count: number;
};

type Walk = { st: Styles; page: number; ord: number; blocks: Block[]; pages: number[]; sizes: number[]; imageOf?: (rid: string) => string | null };

/** 문단 안을 문서 순서로 훑어 글·쪽 나눔·그림 참조를 모은다. */
function runs(p: XNode, w: Walk, out: { text: string; pt?: number; bold?: boolean; images: string[]; pg?: number }) {
  const visit = (x: XNode) => {
    for (const k of x.c) {
      switch (k.n) {
        case 'r': {
          const rPr = kid(k, 'rPr');
          for (const e of k.c) {
            if (e.n === 't') {
              if (e.t.trim() && out.pg === undefined) out.pg = w.page; // 글이 처음 나온 쪽(문단 앞의 쪽 표식은 그 문단이 새 쪽 첫머리라는 뜻)
              if (e.t && out.pt === undefined && e.t.trim()) { out.pt = Number(kid(rPr, 'sz')?.a.val) / 2 || undefined; out.bold = kid(rPr, 'b') ? onOf(kid(rPr, 'b')) : undefined; }
              out.text += e.t;
            } else if (e.n === 'tab') out.text += '\t';
            else if (e.n === 'noBreakHyphen') out.text += '-';
            else if (e.n === 'cr') out.text += '\n';
            else if (e.n === 'br') { if (e.a.type === 'page') w.page++; else if (e.a.type !== 'column') out.text += '\n'; }
            else if (e.n === 'lastRenderedPageBreak') w.page++;
            else if (e.n === 'drawing' || e.n === 'pict') {
              const find = (y: XNode) => { for (const z of y.c) { if (z.n === 'blip' && z.a.embed) out.images.push(z.a.embed); else if (z.n === 'imagedata' && z.a.id) out.images.push(z.a.id); else find(z); } };
              find(e);
            }
          }
          break;
        }
        case 'hyperlink': case 'smartTag': case 'ins': case 'sdt': case 'sdtContent': case 'fldSimple': case 'customXml': visit(k); break;
        default: break; // pPr·bookmark·del(지운 글) 등은 건너뛴다
      }
    }
  };
  visit(p);
}

function paraBlock(p: XNode, w: Walk, ord: number, inTable: boolean): { text: string; blocks: Block[]; pg?: number } {
  const pPr = kid(p, 'pPr');
  if (kid(pPr, 'pageBreakBefore') && onOf(kid(pPr, 'pageBreakBefore')) && !inTable) w.page++;
  const r = { text: '', pt: undefined as number | undefined, bold: undefined as boolean | undefined, images: [] as string[], pg: undefined as number | undefined };
  runs(p, w, r);
  const style = styleLook(w.st, kid(pPr, 'pStyle')?.a.val);
  const own = lookOf(kid(pPr, 'rPr'), pPr);
  const pt = r.pt ?? style.pt ?? 0;
  const bold = r.bold ?? style.bold ?? false;
  const align = own.align ?? style.align ?? 'left';
  let text = cleanText(r.text);
  if (kid(pPr, 'numPr') && text.trim() && !inTable) text = `• ${text}`; // 번호·글머리표 서식은 읽지 않고 점으로
  const blocks: Block[] = [];
  if (!inTable && text.trim()) {
    w.sizes.push(pt);
    blocks.push({ kind: 'para', ord, text: text.replace(/[ \t]+$/g, ''), scale: pt, bold, align });
  }
  if (!inTable && w.imageOf) for (const rid of r.images) { const src = w.imageOf(rid); if (src) blocks.push({ kind: 'image', ord, src }); }
  // 다음 쪽으로 끝나는 구역: 쪽을 넘긴다(이어서(continuous)는 넘기지 않는다)
  const sect = kid(pPr, 'sectPr');
  if (sect && !inTable && kid(sect, 'type')?.a.val !== 'continuous') w.page++;
  return { text, blocks, pg: r.pg };
}

function tableBlock(tbl: XNode, w: Walk, ord: number): Block | null {
  const cells: Cell[] = [];
  const open: (Cell | null)[] = []; // 열마다 위에서 이어지는(세로 병합) 칸
  let rows = 0;
  let cols = 0;
  for (const tr of kids(tbl, 'tr')) {
    let col = 0;
    for (const tc of kids(tr, 'tc')) {
      const tcPr = kid(tc, 'tcPr');
      const span = Math.max(1, Number(kid(tcPr, 'gridSpan')?.a.val) || 1);
      const vm = kid(tcPr, 'vMerge');
      let text = '';
      const texts: string[] = [];
      const gather = (x: XNode) => {
        for (const k of x.c) {
          if (k.n === 'p') { const t = paraBlock(k, w, ord, true).text; if (t.trim()) texts.push(t.trim()); }
          else if (k.n === 'tbl') for (const r2 of kids(k, 'tr')) for (const c2 of kids(r2, 'tc')) gather(c2);
          else if (k.n === 'sdt' || k.n === 'sdtContent') gather(k);
        }
      };
      gather(tc);
      text = texts.join('\n');
      if (vm && vm.a.val !== 'restart' && open[col]) { open[col]!.rowSpan++; col += span; continue; } // 위 칸에 이어짐
      const cell: Cell = { row: rows, col, rowSpan: 1, colSpan: span, text };
      cells.push(cell);
      for (let i = 0; i < span; i++) open[col + i] = vm ? cell : null;
      col += span;
    }
    cols = Math.max(cols, col);
    rows++;
  }
  return cells.length ? { kind: 'table', ord, rows, cols, cells } : null;
}

/** document.xml(과 styles.xml)을 읽기 모델로. imageOf는 그림 관계 번호 → 그릴 주소(없으면 그림은 건너뜀). */
export function docxToBlocks(documentXml: string, stylesXml?: string | null, imageOf?: (rid: string) => string | null): DocxRead {
  const body = kid(kid(parseXml(documentXml), 'document'), 'body');
  const w: Walk = { st: readStyles(stylesXml), page: 0, ord: 0, blocks: [], pages: [], sizes: [], imageOf };
  const top = (x: XNode | undefined) => {
    for (const k of x?.c ?? []) {
      if (k.n === 'sdt') { top(kid(k, 'sdtContent')); continue; }
      if (k.n !== 'p' && k.n !== 'tbl') continue;
      const ord = w.ord++;
      w.pages.push(w.page);
      if (k.n === 'p') { const r = paraBlock(k, w, ord, false); w.blocks.push(...r.blocks); if (r.pg !== undefined) w.pages[ord] = r.pg; }
      else { const b = tableBlock(k, w, ord); if (b) w.blocks.push(b); }
    }
  };
  top(body);
  // 글자 크기(pt) → 문서 기준 대비 배수
  const base = baseSize(w.sizes);
  for (const b of w.blocks) if (b.kind === 'para') b.scale = scaleFor(b.scale, base);
  return { blocks: w.blocks, pages: w.pages, count: w.ord };
}

/** 읽기 소스: 순번 범위의 블록을 돌려주고 쪽과 순번을 서로 바꾼다. renderedPages는 화면에 그려진 쪽 수(쪽 번호가 넘지 않게). */
export function docxSource(read: DocxRead, renderedPages: number, dispose: () => void = () => {}): ReadSource {
  const last = Math.max(0, renderedPages - 1);
  const pageOf = (ord: number) => Math.min(last, read.pages[Math.max(0, Math.min(read.count - 1, ord))] ?? 0);
  return {
    count: read.count,
    extract: (from, to) => read.blocks.filter((b) => b.ord >= from && b.ord < to),
    pageOf,
    ordOfPage(page) {
      let lo = 0;
      let hi = read.count;
      while (lo < hi) { const mid = (lo + hi) >> 1; if (pageOf(mid) >= page) hi = mid; else lo = mid + 1; }
      return Math.min(lo, Math.max(0, read.count - 1));
    },
    dispose,
  };
}
