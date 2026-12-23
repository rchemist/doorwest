// 구형 DOC·PPT "글자만 보기"(읽기 전용). 글자 추출은 office-legacy-text.ts가 하고, 여기서는 그 글자를
// 흰 종이 모양(.page.legacy-page)으로 그린다. 서식·그림·머리글·표 모양은 없고, 그 사실을 첫 쪽 맨 위에 적는다.
// 쪽 나눔은 문서의 것이 아니라 화면용이다(블록 높이로 끊는다). 고치기는 없다.
// 확대·찾기·인쇄(PDF로)는 DOCX와 같은 길이다: 쪽 안쪽을 transform으로 줄이고, 찾기 사각형은 Range로 잰다.
import { t } from './i18n.ts';
import type { OfficeDoc, OfficeUi } from './office-types';
import { setSurface } from './zoom';
import { extractDoc, extractPpt, legacyKindOf, LegacyError } from './office-legacy-text';
import type { DocBlock, PptSlide } from './office-legacy-text';

const PAGE_W = 600; // 쪽 폭(배율 1 CSS px)
const PAGE_H = 900; // 이 높이를 넘기 전에 다음 쪽으로 넘긴다(블록 하나가 더 길면 그 쪽만 길다)

const el = (tag: string, cls?: string, text?: string) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};
const mark = (e: HTMLElement) => { e.dataset.b = '1'; return e; };

function docBlocks(blocks: DocBlock[]): HTMLElement[] {
  return blocks.map((b) => {
    if (b.t === 'sep') return el('h3', 'lg-sep', b.text);
    if (b.t === 'p') {
      const p = mark(el('p', 'lg-p'));
      p.textContent = b.text || ' ';
      return p;
    }
    const t = el('div', 'lg-table');
    for (const r of b.rows) {
      const row = el('div', 'lg-row');
      for (const c of r) row.appendChild(mark(el('div', 'lg-cell', c)));
      t.appendChild(row);
    }
    return t;
  });
}

function pptBlocks(slides: PptSlide[]): HTMLElement[] {
  // 장 하나가 블록 하나(= 쪽 하나로 끊는다)
  return slides.map((s, i) => {
    const box = el('section', 'lg-slide');
    box.appendChild(el('div', 'lg-slide-no', t("{a} / {b}장", { a: i + 1, b: slides.length })));
    if (s.title) box.appendChild(mark(el('h2', 'lg-title', s.title)));
    for (const line of s.lines) box.appendChild(mark(el('p', 'lg-p', line)));
    if (!s.title && !s.lines.length) box.appendChild(el('p', 'lg-empty', t("이 장에는 글자가 없어요")));
    return box;
  });
}

export async function open(root: HTMLElement, bytes: Uint8Array, ui: OfficeUi): Promise<OfficeDoc> {
  const kind = legacyKindOf(bytes);
  if (!kind) throw new LegacyError('format', t("구형 Word·PowerPoint 문서가 아니에요"));
  const blocks = kind === 'DOC' ? docBlocks(extractDoc(bytes)) : pptBlocks(extractPpt(bytes));
  await ui.loadStep(3, 0.96, 400, 1);

  const noteText = kind === 'DOC'
    ? t("글자만 보여 드려요. 서식·그림·머리글·표 모양은 빠졌어요.")
    : t("글자만 보여 드려요. 모양·그림·발표자 노트는 빠졌어요.");

  // 화면 밖 상자에서 실제 폭으로 놓아 높이를 재며 쪽을 나눈다.
  const stage = el('div', 'legacy-stage');
  stage.setAttribute('aria-hidden', 'true');
  document.body.appendChild(stage);
  type Pg = { el: HTMLDivElement; inner: HTMLDivElement; body: HTMLElement; w: number; h: number };
  const pages: Pg[] = [];
  const newPage = () => {
    const page = el('div', 'page legacy-page') as HTMLDivElement;
    page.dataset.page = String(pages.length);
    const inner = el('div', 'legacy-inner') as HTMLDivElement;
    const body = el('div', 'lg-body');
    inner.appendChild(body);
    page.appendChild(inner);
    stage.appendChild(page);
    const p = { el: page, inner, body, w: PAGE_W, h: 0 };
    pages.push(p);
    return p;
  };
  let cur = newPage();
  cur.body.appendChild(el('div', 'lg-note', noteText));
  for (const b of blocks) {
    cur.body.appendChild(b);
    // 장(PPT)은 한 쪽에 하나. 글(DOC)은 높이가 넘치면 다음 쪽으로 넘긴다.
    if (kind === 'PPT' ? cur.body.querySelector('.lg-slide') !== b : cur.inner.offsetHeight > PAGE_H && cur.body.children.length > 2) {
      b.remove();
      cur = newPage();
      cur.body.appendChild(b);
    }
  }
  for (const p of pages) p.h = Math.max(p.inner.offsetHeight, 200);
  root.replaceChildren();
  root.classList.add('office-legacy');
  for (const p of pages) root.appendChild(p.el);
  stage.remove();

  setSurface({
    count: () => pages.length,
    el: (i) => pages[i].el,
    size: (i) => [pages[i].w, pages[i].h],
    drawn: () => false,
    redraw: () => {},
    drop: () => {},
  }, PAGE_W);

  function relayout() {
    const scale = ui.cssScale();
    root.dataset.scale = String(scale);
    for (const p of pages) {
      p.el.style.width = `${p.w * scale}px`;
      p.el.style.height = `${p.h * scale}px`;
      p.inner.style.width = `${p.w}px`;
      p.inner.style.height = `${p.h}px`;
      p.inner.style.transform = `scale(${scale})`;
    }
  }
  relayout();

  // 찾기: office-docx와 같다(쪽의 글자 노드를 이어 붙이고 Range 사각형을 쪽 좌표로 바꾼다).
  function search(q: string) {
    const out: { page: number; rects: { x: number; y: number; w: number; h: number }[] }[] = [];
    const needle = q.toLowerCase();
    if (!needle) return out;
    pages.forEach((p, page) => {
      const nodes: Text[] = [];
      const starts: number[] = [];
      let text = '';
      let lastBlock: Element | null = null;
      const walker = document.createTreeWalker(p.body, NodeFilter.SHOW_TEXT);
      for (let n = walker.nextNode() as Text | null; n; n = walker.nextNode() as Text | null) {
        if (!n.data) continue;
        const block = n.parentElement?.closest('[data-b]') ?? null;
        if (lastBlock && block !== lastBlock) text += '\u0000';
        lastBlock = block;
        starts.push(text.length);
        nodes.push(n);
        text += n.data;
      }
      const hay = text.toLowerCase();
      const pr = p.el.getBoundingClientRect();
      const k = pr.width / p.w || 1;
      const locate = (pos: number, end: boolean): [Text, number] => {
        let lo = 0, hi = starts.length - 1;
        while (lo < hi) {
          const mid = (lo + hi + 1) >> 1;
          if (starts[mid] < pos || (!end && starts[mid] === pos)) lo = mid; else hi = mid - 1;
        }
        return [nodes[lo], pos - starts[lo]];
      };
      for (let i = hay.indexOf(needle); i >= 0; i = hay.indexOf(needle, i + needle.length)) {
        const [sn, so] = locate(i, false);
        const [en, eo] = locate(i + needle.length, true);
        const range = document.createRange();
        try {
          range.setStart(sn, Math.min(so, sn.length));
          range.setEnd(en, Math.min(eo, en.length));
        } catch { continue; }
        const rects = Array.from(range.getClientRects())
          .filter((r) => r.width > 0 && r.height > 0)
          .map((r) => ({ x: (r.left - pr.left) / k, y: (r.top - pr.top) / k, w: r.width / k, h: r.height / k }));
        if (rects.length) out.push({ page, rects });
      }
    });
    return out;
  }

  // 인쇄(PDF로): 쪽 안쪽을 복제해 A4에 흘려 넣는다(.flow). 첫 쪽의 "글자만" 안내도 함께 간다.
  async function printPages() {
    return pages.map((p) => {
      const page = el('div', 'print-page legacy-print');
      page.appendChild(p.body.cloneNode(true));
      return page;
    });
  }

  function close() {
    for (const p of pages) p.el.remove();
    root.classList.remove('office-legacy');
  }

  return { pages: pages.length, search, printPages, relayout, close };
}
