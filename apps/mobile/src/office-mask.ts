// 보내기 전 점검: DOCX·XLSX·PPTX의 글자에서 개인정보 번호를 찾고, 번호를 가린 사본 바이트를 만든다.
// 화면 문서와 무관하게 ZIP을 풀어 글자 요소(w:t·a:t·t·w:delText)를 문단(w:p·a:p·si·is) 단위로 이어 찾는다
// — 한 번호가 여러 run으로 쪼개져 있어도 잡힌다. 가린 글은 길이가 같으므로 요소마다 제 몫만 바꿔 넣는다.
// XLSX의 숫자 칸(13자리 주민번호 따위)은 글자 칸(inlineStr)으로 바꿔 가린다. 번호 원문은 로그·화면에 남기지 않는다.
import { Package } from './office-ooxml';
import { findPii, maskText, type PiiFinding } from './pii-find';
import { summarize, type PiiSummary } from './send-check';

export type OfficeMaskKind = 'DOCX' | 'XLSX' | 'PPTX';

// 글자가 들어 있는 파트. 차트의 캐시 값·문서 속성(제목 등)은 다루지 않는다.
const PARTS: Record<OfficeMaskKind, RegExp> = {
  DOCX: /^word\/(document|header\d*|footer\d*|footnotes|endnotes|comments)\.xml$|^word\/diagrams\/data\d*\.xml$/,
  XLSX: /^xl\/(sharedStrings|worksheets\/[^/]+|comments\d*)\.xml$/,
  PPTX: /^ppt\/(slides|notesSlides|diagrams|charts)\/[^/]+\.xml$/,
};
const TEXT = new Set(['t', 'delText']); // 지운 글(변경 내용 추적)도 파일에 남으니 함께 본다
const GROUP = new Set(['p', 'si', 'is']);

// 한 덩어리 = 이어 읽는 글자 요소들. num이면 XLSX 숫자 칸의 <v>(가리면 글자 칸으로 바꾼다).
type Group = { nodes: Element[]; num?: Element };

function groupsOf(doc: XMLDocument, xlsx: boolean): Group[] {
  const map = new Map<Element, Group>();
  const out: Group[] = [];
  for (const el of Array.from(doc.getElementsByTagName('*'))) {
    if (xlsx && el.localName === 'c') {
      // XLSX 칸: 숫자(t 없음·n)와 수식 글자 결과(str)의 캐시 값 <v>
      const t = el.getAttribute('t');
      if (t !== null && t !== 'n' && t !== 'str') continue;
      const v = Array.from(el.children).find((c) => c.localName === 'v');
      if (v) out.push({ nodes: [v], num: t === 'str' ? undefined : el });
      continue;
    }
    if (!TEXT.has(el.localName)) continue;
    let key: Element = el;
    for (let a = el.parentElement; a; a = a.parentElement) if (GROUP.has(a.localName)) { key = a; break; }
    const g = map.get(key);
    if (g) g.nodes.push(el);
    else { const n = { nodes: [el] }; map.set(key, n); out.push(n); }
  }
  return out;
}

const textOf = (g: Group) => g.nodes.map((n) => n.textContent ?? '').join('');

function scan(pkg: Package, kind: OfficeMaskKind, each?: (g: Group, text: string, found: PiiFinding[]) => void): PiiFinding[] {
  const all: PiiFinding[] = [];
  for (const path of Object.keys(pkg.files)) {
    if (!PARTS[kind].test(path)) continue;
    const part = pkg.part(path);
    if (!part) continue;
    let hit = false;
    for (const g of groupsOf(part.doc, kind === 'XLSX')) {
      const text = textOf(g);
      if (!/\d/.test(text)) continue;
      const found = findPii(text);
      if (!found.length) continue;
      all.push(...found);
      hit = true;
      each?.(g, text, found);
    }
    if (hit && each) pkg.touch(path);
  }
  return all;
}

// 숫자 칸을 같은 자리의 글자 칸으로: <c t="inlineStr"><is><t>가린 글</t></is></c>. 수식은 걷어 낸다(다시 계산되면 원문이 나온다).
function toInlineString(c: Element, text: string) {
  const ns = c.namespaceURI;
  for (const ch of Array.from(c.children)) if (ch.localName === 'v' || ch.localName === 'f') ch.remove();
  c.setAttribute('t', 'inlineStr');
  const is = c.ownerDocument.createElementNS(ns, 'is');
  const t = c.ownerDocument.createElementNS(ns, 't');
  t.textContent = text;
  is.appendChild(t);
  c.appendChild(is);
}

function maskGroup(g: Group, text: string, found: PiiFinding[]) {
  const masked = maskText(text, found);
  if (g.num) { toInlineString(g.num, masked); return; }
  if (masked.length !== text.length) {
    // 길이가 달라지는 일은 없어야 하지만, 생기면 첫 요소에 다 넣고 나머지는 비운다(번호가 남는 것보다 낫다).
    g.nodes.forEach((n, i) => { n.textContent = i === 0 ? masked : ''; });
    return;
  }
  let pos = 0;
  for (const n of g.nodes) {
    const len = (n.textContent ?? '').length;
    const next = masked.slice(pos, pos + len);
    if (next !== n.textContent) n.textContent = next;
    pos += len;
  }
}

/** Office 문서에서 개인정보를 찾는다. 열 수 없는 ZIP이면 빈 결과. */
export function findInOffice(bytes: Uint8Array, kind: OfficeMaskKind): PiiSummary {
  try { return summarize(scan(new Package(bytes), kind)); } catch { return summarize([]); }
}

// 문서 미리보기 그림(docProps/thumbnail.*)은 첫 쪽·장의 모습이라 가리기 전의 번호가 그림으로 남을 수 있다. 파트와 관계를 함께 뺀다.
function dropThumbnail(pkg: Package) {
  const rels = pkg.part('_rels/.rels');
  if (!rels) return;
  let touched = false;
  for (const r of Array.from(rels.doc.getElementsByTagName('Relationship'))) {
    if (!(r.getAttribute('Type') ?? '').endsWith('/thumbnail')) continue;
    const target = (r.getAttribute('Target') ?? '').replace(/^\//, '');
    if (target && pkg.has(target)) pkg.remove(target);
    r.remove();
    touched = true;
  }
  if (touched) pkg.touch('_rels/.rels');
}

/** 번호를 가린 사본 바이트. 다시 풀어 남은 번호가 있으면 null. 받은 바이트는 건드리지 않는다. */
export function maskedOfficeBytes(bytes: Uint8Array, kind: OfficeMaskKind): Uint8Array | null {
  const pkg = new Package(bytes);
  scan(pkg, kind, maskGroup);
  dropThumbnail(pkg);
  const out = pkg.bytes();
  if (scan(new Package(out), kind).length) return null;
  return out;
}

// ── PDF로 보내기의 인쇄 쪽 가리기 ─────────────────────────
// DOCX·XLSX는 인쇄용 쪽을 화면 DOM의 복제로 만든다. 그 글자 마디를 문단·칸 단위로 이어 찾아 같은 길이로 가린다.
// PPTX는 쪽을 그림(canvas)으로 그리므로 여기서 가릴 수 없다(부르는 곳이 가리기를 내놓지 않는다).
const BLOCK = 'p,li,td,th,h1,h2,h3,h4,h5,h6,div,section,article';

// 인쇄용 쪽의 글자 마디를 블록 단위로 묶는다(한 번호가 여러 마디로 쪼개져 있어도 이어 찾는다).
function textGroups(pages: HTMLElement[]): Text[][] {
  const out: Text[][] = [];
  for (const page of pages) {
    const groups = new Map<Element, Text[]>();
    const walker = document.createTreeWalker(page, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const t = n as Text;
      const key = t.parentElement?.closest(BLOCK) ?? page;
      const g = groups.get(key);
      if (g) g.push(t); else groups.set(key, [t]);
    }
    out.push(...groups.values());
  }
  return out;
}

/** 인쇄용 쪽 요소들의 글자에서 번호를 가린다. 가린 뒤에도 남은 번호가 있으면 false. */
export function maskPrintPages(pages: HTMLElement[]): boolean {
  const scan = (fix: boolean) => {
    let left = 0;
    for (const nodes of textGroups(pages)) {
      const text = nodes.map((n) => n.data).join('');
      if (!/\d/.test(text)) continue;
      const found = findPii(text);
      if (!found.length) continue;
      left += found.length;
      if (!fix) continue;
      const masked = maskText(text, found);
      if (masked.length !== text.length) { nodes.forEach((n, i) => { n.data = i === 0 ? masked : ''; }); continue; }
      let pos = 0;
      for (const n of nodes) { const next = masked.slice(pos, pos + n.data.length); pos += n.data.length; if (next !== n.data) n.data = next; }
    }
    return left;
  };
  scan(true);
  return scan(false) === 0;
}

/**
 * 인쇄용 쪽의 글자에서 개인정보를 찾는다(고치지 않는다). 구형 DOC·XLS·PPT는 파일 안을 읽어 찾을 수 없어
 * 화면에 보이는 글자(= PDF로 나가는 글자)를 훑는다.
 */
export function findInPages(pages: HTMLElement[]): PiiSummary {
  const all: PiiFinding[] = [];
  for (const nodes of textGroups(pages)) {
    const text = nodes.map((n) => n.data).join('');
    if (/\d/.test(text)) all.push(...findPii(text));
  }
  return summarize(all);
}
