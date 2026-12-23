// DOCX 고치기: 문단(w:p) 하나가 고칠 자리 하나다. 표 칸을 누르면 그 칸의 문단, 본문을 누르면 그 문단.
// 빈 표 칸·빈 문단(양식의 빈칸)도 자리다.
//
// 잇기: 그리기 전에 word/document.xml 본문의 모든 w:p에 책갈피 표식(w:bookmarkStart, 이름 dwp_<번호>)을
// 넣은 사본을 docx-preview에 넘긴다. docx-preview는 책갈피를 <span id="dwp_N">으로 그리므로 DOM 문단과
// XML 문단 번호가 문서 순서 세기에 기대지 않고 정확히 이어진다. 쪽 표식으로 둘로 나뉜 문단의 뒤쪽(표식
// 없음)은 바로 앞 표식 문단에 붙인다. 원본 XML(표식 없음)은 메모리에 두고 고친 다음 저장 때만 다시 쓴다.
//
// 쓰기: 문단의 글자 run(그림·필드·쪽 나눔이 없는 w:r)을 모두 빼고, 그 자리에 첫 run의 서식(w:rPr)을 딴
// run 하나(w:t xml:space="preserve", 줄바꿈은 w:br, 탭은 w:tab)를 넣는다. 빈 문단은 문단 표시 서식
// (w:pPr/w:rPr)을 딴다. 화면은 그 문단 DOM만 고친다(docx-preview를 다시 돌리지 않는다).
import { strToU8, zipSync } from 'fflate';
import type { Zippable } from 'fflate';
import type { OfficeEdit, OfficeSpot } from './office-types';
import { Package, REL_NS, W_NS, XML_NS, child, findRe, resolvePath } from './office-ooxml';
import type { Page } from './office-docx';

const MARK = 'dwp_';
const MARK_ID = 900000000; // 문서의 책갈피 번호와 겹치지 않을 큰 번호(그리기용 사본에만 쓴다)
type Rect = { x: number; y: number; w: number; h: number };

export type DocxPrep = { pkg: Package; path: string; paras: Element[]; renderBytes: Uint8Array };

// 패키지에서 본문 파트 경로(_rels/.rels의 officeDocument).
function mainPath(pkg: Package): string {
  const rels = pkg.part('_rels/.rels');
  if (rels) {
    for (const r of Array.from(rels.doc.getElementsByTagNameNS(REL_NS, 'Relationship'))) {
      if ((r.getAttribute('Type') ?? '').endsWith('/officeDocument')) return resolvePath('', r.getAttribute('Target') ?? '');
    }
  }
  return 'word/document.xml';
}

/** 원본을 풀고, 문단 표식을 넣은 그리기용 사본을 만든다. 본문을 읽지 못하면 null(고치기 없음). */
export function prepareDocx(bytes: Uint8Array): DocxPrep | null {
  const pkg = new Package(bytes);
  const path = mainPath(pkg);
  const part = pkg.part(path);
  const body = part?.doc.getElementsByTagNameNS(W_NS, 'body')[0];
  if (!part || !body) return null;
  const paras = Array.from(body.getElementsByTagNameNS(W_NS, 'p'));
  const marks = paras.map((p, i) => {
    const b = part.doc.createElementNS(W_NS, 'w:bookmarkStart');
    b.setAttributeNS(W_NS, 'w:id', String(MARK_ID + i));
    b.setAttributeNS(W_NS, 'w:name', MARK + i);
    const ppr = child(p, W_NS, 'pPr');
    p.insertBefore(b, ppr ? ppr.nextSibling : p.firstChild);
    return b;
  });
  const xml = part.decl + new XMLSerializer().serializeToString(part.doc.documentElement);
  for (const m of marks) m.remove(); // 원본 DOM은 표식 없이 둔다(저장용).
  const files: Zippable = {};
  for (const [name, b] of Object.entries(pkg.files)) files[name] = name === path ? strToU8(xml) : b;
  return { pkg, path, paras, renderBytes: zipSync(files, { level: 0 }) };
}

// ── XML 문단 다루기 ─────────────────────────────────────────

const isW = (e: Element, local: string) => e.namespaceURI === W_NS && e.localName === local;

function ownerP(el: Element): Element | null {
  for (let e = el.parentElement; e; e = e.parentElement) if (isW(e, 'p')) return e;
  return null;
}

// 문단 안에서 글자만 가진 run들(문서 순서). 필드(fldChar 사이·fldSimple)·지운 글자·그림·쪽 나눔 run은 빼서 그대로 둔다.
function textRuns(p: Element): Element[] {
  const out: Element[] = [];
  let depth = 0;
  for (const r of Array.from(p.getElementsByTagNameNS(W_NS, 'r'))) {
    if (ownerP(r) !== p) continue; // 글상자 안쪽 문단의 run
    let skip = false;
    for (let e = r.parentElement; e && e !== p; e = e.parentElement) {
      if (isW(e, 'fldSimple') || isW(e, 'del') || isW(e, 'moveFrom')) { skip = true; break; }
    }
    let keep = true;
    for (let c = r.firstElementChild; c; c = c.nextElementSibling) {
      if (c.namespaceURI !== W_NS && c.localName !== 'AlternateContent') continue;
      const n = c.localName;
      if (n === 'fldChar') {
        const t = c.getAttributeNS(W_NS, 'fldCharType');
        if (t === 'begin') depth++;
        else if (t === 'end') depth = Math.max(0, depth - 1);
        keep = false;
      } else if (n === 'instrText' || n === 'drawing' || n === 'pict' || n === 'object' || n === 'AlternateContent' || n === 'ruby' || n === 'footnoteReference' || n === 'endnoteReference' || n === 'sym') {
        keep = false;
      } else if (n === 'br') {
        const t = c.getAttributeNS(W_NS, 'type');
        if (t === 'page' || t === 'column') keep = false;
      }
    }
    if (!skip && keep && depth === 0) out.push(r);
  }
  return out;
}

function runText(r: Element): string {
  let s = '';
  for (let c = r.firstElementChild; c; c = c.nextElementSibling) {
    if (c.namespaceURI !== W_NS) continue;
    switch (c.localName) {
      case 't': s += c.textContent ?? ''; break;
      case 'tab': s += '\t'; break;
      case 'br': case 'cr': s += '\n'; break;
      case 'noBreakHyphen': s += '-'; break;
    }
  }
  return s;
}

const paraText = (p: Element) => textRuns(p).map(runText).join('');

// 새 run의 서식: 첫 글자 run의 rPr, 없으면 문단 표시 서식(pPr/rPr)에서 고치기 표시만 뺀 것.
function baseRPr(p: Element, runs: Element[]): Element | null {
  for (const r of runs) {
    const rp = child(r, W_NS, 'rPr');
    if (rp && runText(r)) return rp.cloneNode(true) as Element;
  }
  const first = runs[0] && child(runs[0], W_NS, 'rPr');
  if (first) return first.cloneNode(true) as Element;
  const mark = child(p, W_NS, 'pPr') && child(child(p, W_NS, 'pPr')!, W_NS, 'rPr');
  if (!mark) return null;
  const rp = mark.cloneNode(true) as Element;
  for (const n of ['ins', 'del', 'moveFrom', 'moveTo', 'rPrChange']) { const x = child(rp, W_NS, n); x?.remove(); }
  return rp;
}

function setT(t: Element, text: string) {
  t.textContent = text;
  if (/^\s|\s$/.test(text)) t.setAttributeNS(XML_NS, 'xml:space', 'preserve');
}

function buildRun(doc: XMLDocument, rPr: Element | null, text: string): Element {
  const r = doc.createElementNS(W_NS, 'w:r');
  if (rPr) r.appendChild(rPr);
  // 줄바꿈은 w:br, 탭은 w:tab, 나머지는 w:t(xml:space="preserve")로 나눠 넣는다.
  for (const part of text.split(/(\n|\t)/)) {
    if (!part) continue;
    if (part === '\n') r.appendChild(doc.createElementNS(W_NS, 'w:br'));
    else if (part === '\t') r.appendChild(doc.createElementNS(W_NS, 'w:tab'));
    else {
      const t = doc.createElementNS(W_NS, 'w:t');
      t.setAttributeNS(XML_NS, 'xml:space', 'preserve');
      t.textContent = part;
      r.appendChild(t);
    }
  }
  return r;
}

function writeParagraph(p: Element, text: string) {
  const doc = p.ownerDocument as XMLDocument;
  const runs = textRuns(p);
  const rPr = baseRPr(p, runs);
  const anchor = runs[0];
  const parent = anchor?.parentElement ?? p;
  const fresh = text ? buildRun(doc, rPr, text) : null;
  if (fresh) {
    if (anchor) parent.insertBefore(fresh, anchor);
    else p.appendChild(fresh);
  }
  for (const r of runs) {
    const par = r.parentElement;
    r.remove();
    // 글자를 빼고 비어 버린 연결·스마트 태그·고치기 표시 껍데기는 함께 걷는다.
    if (par && par !== p && !par.firstElementChild && (isW(par, 'hyperlink') || isW(par, 'smartTag') || isW(par, 'ins') || isW(par, 'customXml'))) par.remove();
  }
}

// ── 화면(DOM) 다루기 ────────────────────────────────────────

// 문단 표시 서식을 CSS로(빈 문단에 새로 쓴 글자의 크기·굵기를 맞춘다).
function rPrStyle(rPr: Element | null): Partial<CSSStyleDeclaration> {
  const st: Partial<CSSStyleDeclaration> = {};
  if (!rPr) return st;
  const val = (n: string) => { const e = child(rPr, W_NS, n); return e ? e.getAttributeNS(W_NS, 'val') ?? '' : null; };
  const on = (n: string) => { const v = val(n); return v !== null && v !== '0' && v !== 'false'; };
  const sz = Number(val('sz'));
  if (sz) st.fontSize = `${sz / 2}pt`;
  if (on('b')) st.fontWeight = 'bold';
  if (on('i')) st.fontStyle = 'italic';
  const color = val('color');
  if (color && /^[0-9a-f]{6}$/i.test(color)) st.color = `#${color}`;
  const f = child(rPr, W_NS, 'rFonts');
  const face = f && (f.getAttributeNS(W_NS, 'eastAsia') || f.getAttributeNS(W_NS, 'ascii') || f.getAttributeNS(W_NS, 'hAnsi'));
  if (face) st.fontFamily = `'${face}'`;
  return st;
}

const hasMedia = (n: Node) => n instanceof Element && (n.matches('img, svg, canvas, div, object') || !!n.querySelector('img, svg, canvas, div, object'));
const isMark = (n: Node) => n instanceof HTMLElement && n.tagName === 'SPAN' && n.id.startsWith(MARK);

export function createDocxEdit(prep: DocxPrep, pages: Page[], relayout: () => void): OfficeEdit {
  const { pkg, path, paras } = prep;
  // 문단 번호 → 그 문단을 그린 DOM 문단들(쪽 표식으로 나뉘면 둘 이상)과 쪽 번호.
  const groups = new Map<number, { el: HTMLElement; page: number }[]>();
  pages.forEach((pg, page) => {
    let cur = -1;
    for (const el of Array.from(pg.section.querySelectorAll<HTMLElement>('article p'))) {
      const m = Array.from(el.children).find(isMark);
      if (m) cur = Number(m.id.slice(MARK.length));
      else if (cur < 0) {
        // 쪽의 첫 문단에 표식이 없으면 앞 쪽 마지막 문단의 뒤쪽이다.
        for (let k = page - 1; k >= 0 && cur < 0; k--) {
          const prev = Array.from(pages[k].section.querySelectorAll<HTMLElement>('article p span[id^="' + MARK + '"]')).pop();
          if (prev) cur = Number(prev.id.slice(MARK.length));
        }
      }
      if (cur < 0 || !paras[cur]) continue;
      // 표식 없는 문단은 나뉜 뒤쪽일 때만 붙인다(표 칸·글상자 안의 문단은 모두 표식이 있다).
      if (!m && el.closest('td')) continue;
      const g = groups.get(cur) ?? [];
      g.push({ el, page });
      groups.set(cur, g);
    }
  });
  const indexOf = new Map<HTMLElement, number>();
  for (const [i, g] of groups) for (const { el } of g) indexOf.set(el, i);
  let changed = false;

  // 문단 DOM을 새 글자로 바꾼다. 그림이 든 run과 표식은 남긴다.
  function paint(i: number, text: string) {
    const g = groups.get(i);
    if (!g) return;
    let template: HTMLElement | null = null;
    let at: Node | null = null;
    for (const { el } of g) {
      for (const n of Array.from(el.childNodes)) {
        if (isMark(n) || hasMedia(n)) continue;
        if (!template && n instanceof HTMLElement && n.textContent) {
          const span = n.tagName === 'SPAN' ? n : n.querySelector('span');
          if (span) template = span;
        }
        if (!at && el === g[0].el) at = n.nextSibling;
        n.remove();
      }
    }
    const span = template ? (template.cloneNode(false) as HTMLElement) : document.createElement('span');
    if (!template) Object.assign(span.style, rPrStyle(baseRPr(paras[i], [])));
    span.removeAttribute('id');
    span.textContent = text;
    const first = g[0].el;
    if (at && at.parentNode === first) first.insertBefore(span, at);
    else first.appendChild(span);
    // 글자가 늘어 쪽이 길어졌으면 쪽 상자를 늘린다.
    let grew = false;
    for (const pg of new Set(g.map((x) => pages[x.page]))) {
      const h = pg.section.offsetHeight;
      if (h > pg.h) { pg.h = h; grew = true; }
    }
    if (grew) relayout();
  }

  function setText(id: string, text: string) {
    const i = Number(id.slice(1));
    const p = paras[i];
    if (!p) return;
    writeParagraph(p, text);
    changed = true;
    paint(i, text);
  }

  function hit(page: number, x: number, y: number): OfficeSpot | null {
    const pg = pages[page];
    if (!pg) return null;
    const pr = pg.el.getBoundingClientRect();
    const k = pr.width / pg.w || 1;
    const cx = pr.left + x * k;
    const cy = pr.top + y * k;
    const inside = (r: DOMRect) => r.width > 0 && cx >= r.left && cx <= r.right && cy >= r.top && cy <= r.bottom;
    // 가장 안쪽 표 칸
    let td: HTMLElement | null = null;
    let area = Infinity;
    for (const c of Array.from(pg.section.querySelectorAll<HTMLElement>('article td'))) {
      const r = c.getBoundingClientRect();
      if (inside(r) && r.width * r.height < area) { area = r.width * r.height; td = c; }
    }
    const cands = Array.from(pg.section.querySelectorAll<HTMLElement>('article p'))
      .filter((el) => indexOf.has(el) && (td ? el.closest('td') === td : !el.closest('td')));
    let best: HTMLElement | null = null;
    let dist = td ? Infinity : 8 * k; // 본문은 문단 위·아래 8px까지만 그 문단으로 본다
    for (const el of cands) {
      const r = el.getBoundingClientRect();
      if (r.width && cx >= r.left - 2 && cx <= r.right + 2 && cy >= r.top && cy <= r.bottom) { best = el; break; }
      const d = cy < r.top ? r.top - cy : cy - r.bottom;
      if (d < dist) { dist = d; best = el; }
    }
    if (!best) return null;
    const i = indexOf.get(best)!;
    const text = paraText(paras[i]);
    const box = (td ?? best).getBoundingClientRect();
    const rect: Rect = { x: (box.left - pr.left) / k, y: (box.top - pr.top) / k, w: box.width / k, h: box.height / k };
    // 칸 채우기 힌트: 같은 줄 왼쪽 칸의 글자(성명·연락처 따위). 본문은 문단 자기 글자(「성명:」 꼴).
    let hint: string | null = null;
    if (td) {
      for (let s = td.previousElementSibling; s && !hint; s = s.previousElementSibling) hint = s.textContent?.trim() || null;
    } else hint = text.trim() || null;
    return { id: `p${i}`, text, rect, hint, multiline: text.includes('\n') };
  }

  function replaceAll(q: string, r: string): number {
    if (!q) return 0;
    let n = 0;
    for (const i of groups.keys()) {
      const p = paras[i];
      const before = paraText(p);
      const count = before.match(findRe(q))?.length ?? 0;
      if (!count) continue;
      // 먼저 run 안에서 바꿔 서식을 살린다. run 경계를 넘는 것이 남으면 문단 전체를 다시 쓴다.
      for (const run of textRuns(p)) {
        for (const t of Array.from(run.getElementsByTagNameNS(W_NS, 't'))) {
          const s = t.textContent ?? '';
          const next = s.replace(findRe(q), () => r);
          if (next !== s) setT(t, next);
        }
      }
      const after = before.replace(findRe(q), () => r);
      if (paraText(p) !== after) writeParagraph(p, after);
      // 화면: 글자 노드 안에서 바꿔 서식을 살리고, 결과가 다르면 문단을 다시 그린다.
      const g = groups.get(i)!;
      for (const { el } of g) {
        const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
        for (let t = walker.nextNode() as Text | null; t; t = walker.nextNode() as Text | null) {
          const next = t.data.replace(findRe(q), () => r);
          if (next !== t.data) t.data = next;
        }
      }
      const shown = g.map(({ el }) => el.textContent ?? '').join('');
      if (shown.replace(/\s/g, '') !== after.replace(/\s/g, '')) paint(i, after);
      n += count;
      changed = true;
    }
    return n;
  }

  async function save(): Promise<Uint8Array> {
    if (changed) { pkg.touch(path); changed = false; }
    return pkg.bytes();
  }

  return { hit, setText, replaceAll, save };
}

