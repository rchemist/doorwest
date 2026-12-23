// 구형 Word(.doc)·PowerPoint(.ppt)에서 글자만 뽑는 읽기 전용 추출기. 화면과 무관한 순수 코드다(Node 시험이 그대로 부른다).
// OLE 복합 문서는 SheetJS가 내장한 CFB(Apache-2.0)로 풀고, 그 안의 글자 위치는 마이크로소프트가 공개한
// [MS-DOC]·[MS-PPT] 명세(Open Specifications Promise)대로 직접 읽는다. 서식·그림·표 모양은 읽지 않는다.
// 기기 밖으로 아무것도 보내지 않는다.
import { CFB } from 'xlsx';
import { t } from './i18n.ts';

/** reason: encrypted 암호 · old 너무 옛 판 · format 이 형식이 아님 · broken 깨졌거나 모르는 구조 */
export class LegacyError extends Error {
  readonly reason: 'encrypted' | 'old' | 'format' | 'broken';
  constructor(reason: 'encrypted' | 'old' | 'format' | 'broken', msg: string) {
    super(msg);
    this.reason = reason;
  }
}

export type DocBlock =
  | { t: 'p'; text: string }
  /** 표: 칸이 어느 열인지는 알 수 없어(서식을 읽지 않는다) 글자가 든 칸만 읽는 순서대로 줄(행 추정)에 담는다. */
  | { t: 'table'; rows: string[][] }
  | { t: 'sep'; text: string };

export type PptSlide = { title: string; lines: string[] };

type Entry = { content?: ArrayLike<number> };
type Cfb = { FileIndex: unknown[] };

/** CFB 안의 스트림 하나(이름은 대소문자 무시). 없으면 null. */
function stream(cfb: Cfb, name: string): Uint8Array | null {
  const e = (CFB as unknown as { find(c: Cfb, n: string): Entry | null }).find(cfb, name);
  if (!e?.content) return null;
  return e.content instanceof Uint8Array ? e.content : Uint8Array.from(e.content);
}

function openCfb(bytes: Uint8Array): Cfb {
  try {
    return (CFB as unknown as { read(b: Uint8Array, o: { type: string }): Cfb }).read(bytes, { type: 'array' });
  } catch {
    throw new LegacyError('format', t("OLE 복합 문서가 아니에요"));
  }
}

/** 열 수 있는 구형 형식인지 스트림 이름으로 가린다. 모르면 null. */
export function legacyKindOf(bytes: Uint8Array): 'DOC' | 'PPT' | null {
  const cfb = openCfb(bytes);
  if (stream(cfb, 'WordDocument')) return 'DOC';
  if (stream(cfb, 'PowerPoint Document')) return 'PPT';
  return null;
}

// ── DOC ───────────────────────────────────────────────────────

const u16 = (b: Uint8Array, o: number) => b[o] | (b[o + 1] << 8);
const u32 = (b: Uint8Array, o: number) => (b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24)) >>> 0;
const MAX_CHARS = 4_000_000;

type Piece = { cp0: number; cp1: number; off: number; wide: boolean };

/** 글자 조각표(CLX)를 읽어 문서 글자 위치(cp) → 파일 안 바이트 위치로 잇는다. */
function pieces(table: Uint8Array, fcClx: number, lcbClx: number): Piece[] {
  let p = fcClx;
  const end = fcClx + lcbClx;
  if (!lcbClx || end > table.length) throw new LegacyError('broken', t("글자 조각표가 없어요"));
  // Prc(0x01)는 건너뛰고 Pcdt(0x02)를 찾는다.
  while (p < end && table[p] === 0x01) p += 3 + u16(table, p + 1);
  if (table[p] !== 0x02) throw new LegacyError('broken', t("글자 조각표를 못 찾았어요"));
  const lcb = u32(table, p + 1);
  const plc = p + 5;
  const n = Math.floor((lcb - 4) / 12);
  if (n < 1 || plc + lcb > table.length) throw new LegacyError('broken', t("글자 조각표가 깨졌어요"));
  const out: Piece[] = [];
  for (let i = 0; i < n; i++) {
    const cp0 = u32(table, plc + i * 4);
    const cp1 = u32(table, plc + (i + 1) * 4);
    const fc = u32(table, plc + (n + 1) * 4 + i * 8 + 2);
    const compressed = (fc & 0x40000000) !== 0;
    const off = compressed ? (fc & 0x3fffffff) >>> 1 : fc & 0x3fffffff;
    if (cp1 < cp0) throw new LegacyError('broken', t("글자 조각표가 깨졌어요"));
    out.push({ cp0, cp1, off, wide: !compressed });
  }
  return out;
}

const cp1252 = new TextDecoder('windows-1252');
const utf16 = new TextDecoder('utf-16le');

/** 문서 글자 위치 [from, to)의 글자(조각마다 8비트 압축 또는 UTF-16). */
function rawText(word: Uint8Array, ps: Piece[], from: number, to: number): string {
  const parts: string[] = [];
  let total = 0;
  for (const p of ps) {
    const a = Math.max(from, p.cp0);
    const b = Math.min(to, p.cp1);
    if (b <= a) continue;
    const n = b - a;
    const start = p.off + (p.wide ? (a - p.cp0) * 2 : a - p.cp0);
    const stop = start + (p.wide ? n * 2 : n);
    if (stop > word.length) throw new LegacyError('broken', t("글자가 파일 끝을 넘어가요"));
    parts.push((p.wide ? utf16 : cp1252).decode(word.subarray(start, stop)));
    total += n;
    if (total > MAX_CHARS) break;
  }
  return parts.join('');
}

/** 필드 명령(\x13 … \x14)과 그림 표식 따위를 걷고 보이는 글자만 남긴다. */
export function cleanDocText(raw: string): string {
  const out: string[] = [];
  const hidden: boolean[] = []; // 필드 겹침: 명령부(true)에 있으면 글자를 버린다
  const off = () => hidden.includes(true);
  for (const ch of raw) {
    const c = ch.charCodeAt(0);
    if (c === 0x13) { hidden.push(true); continue; }
    if (c === 0x14) { if (hidden.length) hidden[hidden.length - 1] = false; continue; }
    if (c === 0x15) { hidden.pop(); continue; }
    if (off()) continue;
    if (c === 0x0d || c === 0x07) out.push(ch);
    else if (c === 0x0b) out.push('\n');
    else if (c === 0x0c) out.push('\r'); // 쪽·구역 나눔은 문단 끝으로 본다
    else if (c === 0x09) out.push(' ');
    else if (c === 0x1e) out.push('-');
    else if (c === 0xa0) out.push(' ');
    else if (c < 0x20) continue; // 그림(0x01)·각주 표식(0x02)·그린 개체(0x08)·선택 하이픈(0x1F) 따위
    else out.push(ch);
  }
  return out.join('');
}

/** 글자를 문단·표로 나눈다. 칸 끝(\x07)이 이어지면 표로 본다. */
export function blocksOf(text: string): DocBlock[] {
  const blocks: DocBlock[] = [];
  let cur = '';
  let pend: string[] = []; // 칸 안 문단(아직 칸 끝을 못 만난 것)
  let rows: string[][] = [];
  let row: string[] = [];
  let inTable = false;
  let afterRowEnd = false;
  let run = 0; // 연달아 온 칸 끝 개수
  const flushTable = () => {
    if (row.length) rows.push(row);
    if (rows.length) blocks.push({ t: 'table', rows });
    rows = [];
    row = [];
    pend = [];
    inTable = false;
    afterRowEnd = false;
    run = 0;
  };
  const para = (s: string) => blocks.push({ t: 'p', text: s });
  for (const ch of text) {
    if (ch === '\r') {
      run = 0;
      if (inTable && !afterRowEnd) { pend.push(cur); cur = ''; continue; }
      if (inTable) flushTable();
      para(cur);
      cur = '';
    } else if (ch === '\x07') {
      const cell = [...pend, cur].filter((s) => s.trim()).join('\n');
      pend = [];
      cur = '';
      inTable = true;
      afterRowEnd = false;
      run++;
      if (cell) { row.push(cell); run = 1; }
      else if (run >= 2) {
        // 빈 칸 끝이 이어지면 행 끝으로 본다(빈 칸과 행 끝은 글자만으로는 가릴 수 없다).
        if (row.length) rows.push(row);
        row = [];
        afterRowEnd = true;
        run = 0;
      }
    } else cur += ch;
  }
  if (inTable) flushTable();
  if (cur) para(cur);
  // 문단 사이 빈 줄은 하나로 줄인다.
  const out: DocBlock[] = [];
  for (const b of blocks) {
    if (b.t === 'p' && !b.text.trim() && (!out.length || (out[out.length - 1].t === 'p' && !(out[out.length - 1] as { text: string }).text.trim()))) continue;
    out.push(b);
  }
  while (out.length && out[out.length - 1].t === 'p' && !(out[out.length - 1] as { text: string }).text.trim()) out.pop();
  return out;
}

/** .doc(Word 97~2003)에서 본문과 글상자의 글자를 뽑는다. */
export function extractDoc(bytes: Uint8Array): DocBlock[] {
  const cfb = openCfb(bytes);
  const word = stream(cfb, 'WordDocument');
  if (!word || word.length < 0x200) throw new LegacyError('format', t("Word 문서가 아니에요"));
  if (u16(word, 0) !== 0xa5ec) throw new LegacyError('format', t("Word 문서가 아니에요"));
  const nFib = u16(word, 2);
  if (nFib < 0xc1) throw new LegacyError('old', t("Word 6·95 이전 형식이에요"));
  const flags = u16(word, 0x0a);
  if (flags & 0x0100) throw new LegacyError('encrypted', t("암호가 걸린 문서예요"));
  const table = stream(cfb, flags & 0x0200 ? '1Table' : '0Table');
  if (!table) throw new LegacyError('broken', t("표 스트림이 없어요"));
  // FIB: FibBase(32) → csw·FibRgW → cslw·FibRgLw → cbRgFcLcb·FibRgFcLcb
  const csw = u16(word, 0x20);
  const lwAt = 0x22 + csw * 2;
  const cslw = u16(word, lwAt);
  const lw = lwAt + 2;
  const fcAt = lw + cslw * 4;
  const cbFc = u16(word, fcAt);
  const fc = fcAt + 2;
  if (cslw < 11 || cbFc < 34 || fc + 34 * 8 > word.length) throw new LegacyError('broken', t("FIB가 짧아요"));
  const ccp = (i: number) => u32(word, lw + i * 4);
  const ccpText = ccp(3);
  const ccpFtn = ccp(4);
  const ccpHdd = ccp(5);
  const ccpAtn = ccp(7);
  const ccpEdn = ccp(8);
  const ccpTxbx = ccp(9);
  const ps = pieces(table, u32(word, fc + 33 * 8), u32(word, fc + 33 * 8 + 4));
  const main = rawText(word, ps, 0, Math.min(ccpText, MAX_CHARS));
  const blocks = blocksOf(cleanDocText(main));
  const txStart = ccpText + ccpFtn + ccpHdd + ccpAtn + ccpEdn;
  if (ccpTxbx > 1) {
    const tx = blocksOf(cleanDocText(rawText(word, ps, txStart, Math.min(txStart + ccpTxbx, txStart + MAX_CHARS))));
    if (tx.some((b) => (b.t === 'p' ? b.text.trim() : true))) {
      blocks.push({ t: 'sep', text: t("글상자 안의 글자") }, ...tx);
    }
  }
  if (!blocks.some((b) => (b.t === 'p' ? b.text.trim() : true))) throw new LegacyError('broken', t("읽을 글자가 없어요"));
  return blocks;
}

// ── PPT ───────────────────────────────────────────────────────

const R_SLIDE = 0x03ee; // SlideContainer
const R_NOTES = 0x03f0; // NotesContainer(발표자 노트: 읽지 않는다)
const R_MASTER = 0x03f8; // MainMasterContainer(자리 표시 문구뿐)
const R_NMASTER = 0x03f2;
const R_SLWT = 0x0ff0; // SlideListWithTextContainer
const R_PERSIST = 0x03f3; // SlidePersistAtom
const R_TXTYPE = 0x0f9f; // TextHeaderAtom
const R_CHARS = 0x0fa0; // TextCharsAtom(UTF-16)
const R_BYTES = 0x0fa8; // TextBytesAtom(0~255)

type Rec = { type: number; ver: number; inst: number; start: number; end: number };

function* records(b: Uint8Array, from: number, to: number): Generator<Rec> {
  let p = from;
  while (p + 8 <= to) {
    const vi = u16(b, p);
    const len = u32(b, p + 4);
    const start = p + 8;
    const end = start + len;
    if (end > to) return; // 깨진 기록은 거기서 멈춘다
    yield { type: u16(b, p + 2), ver: vi & 0xf, inst: vi >> 4, start, end };
    p = end;
  }
}

const latin1 = (b: Uint8Array) => { let o = ''; for (let i = 0; i < b.length; i += 0x2000) o += String.fromCharCode.apply(null, b.subarray(i, i + 0x2000) as unknown as number[]); return o; };

const R_USEREDIT = 0x0ff5; // UserEditAtom(저장할 때마다 하나: 옛 판을 가리킨다)
const R_PERSISTDIR = 0x1772; // PersistDirectoryAtom(개체 번호 → 스트림 위치)

/** 증분 저장 이력을 따라 가장 새 판의 개체 번호 → 위치 표와 문서 개체 번호를 얻는다. 못 읽으면 null(선형 읽기로 되돌아간다). */
function currentPersist(cfb: Cfb, s: Uint8Array): { map: Map<number, number>; doc: number } | null {
  const cu = stream(cfb, 'Current User');
  if (!cu || cu.length < 20) return null;
  let at = u32(cu, 16); // CurrentUserAtom.offsetToCurrentEdit
  const map = new Map<number, number>();
  let doc = -1;
  const seen = new Set<number>();
  while (at > 0 && at + 8 + 20 <= s.length && !seen.has(at) && seen.size < 4096) {
    seen.add(at);
    if (u16(s, at + 2) !== R_USEREDIT) return null;
    const d = at + 8;
    const lastEdit = u32(s, d + 8), dirAt = u32(s, d + 12), docRef = u32(s, d + 16);
    if (doc < 0) doc = docRef;
    if (dirAt + 8 > s.length || u16(s, dirAt + 2) !== R_PERSISTDIR) return null;
    const dEnd = Math.min(s.length, dirAt + 8 + u32(s, dirAt + 4));
    for (let p = dirAt + 8; p + 4 <= dEnd;) {
      const v = u32(s, p); p += 4;
      const first = v & 0xfffff, cnt = v >>> 20;
      for (let k = 0; k < cnt && p + 4 <= dEnd; k++, p += 4) if (!map.has(first + k)) map.set(first + k, u32(s, p)); // 새 판이 먼저
    }
    at = lastEdit;
  }
  return doc >= 0 && map.has(doc) ? { map, doc } : null;
}

const paras = (s: string) => s.replace(/\r\n/g, '\r').split(/[\r\n\x0b\x0c]/).map((x) => x.replace(/[\x00-\x08\x0e-\x1f]/g, '').trim()).filter(Boolean);

/** .ppt(PowerPoint 97~2003)에서 장마다 제목과 글자 줄을 뽑는다. */
export function extractPpt(bytes: Uint8Array): PptSlide[] {
  const cfb = openCfb(bytes);
  const s = stream(cfb, 'PowerPoint Document');
  if (!s) throw new LegacyError('format', t("PowerPoint 문서가 아니에요"));
  if (stream(cfb, 'EncryptedSummary')) throw new LegacyError('encrypted', t("암호가 걸린 문서예요"));
  type Txt = { title: boolean; lines: string[] };
  const fromList: Txt[][] = []; // 글자 목록(SlideListWithText)에서 장마다
  const fromSlides: Txt[][] = []; // 장 본문(SlideContainer) 안에서 장마다
  let textType = -1;
  const persistIds: number[] = []; // 글자 목록의 장 순서대로 개체 번호
  const take = (r: Rec, into: Txt[]) => {
    const t = r.type === R_CHARS ? utf16.decode(s.subarray(r.start, r.end - ((r.end - r.start) & 1))) : latin1(s.subarray(r.start, r.end));
    const lines = paras(t);
    if (lines.length) into.push({ title: textType === 0 || textType === 6, lines });
  };
  const walk = (from: number, to: number, ctx: { into: Txt[] | null; list: boolean }) => {
    for (const r of records(s, from, to)) {
      if (r.ver === 0xf) {
        if (r.type === R_NOTES || r.type === R_MASTER || r.type === R_NMASTER) continue;
        if (r.type === R_SLIDE) {
          const into: Txt[] = [];
          fromSlides.push(into);
          textType = -1;
          walk(r.start, r.end, { into, list: false });
        } else if (r.type === R_SLWT) {
          if (r.inst === 0) walk(r.start, r.end, { into: null, list: true }); // 0=장 · 1=마스터 · 2=노트
        } else walk(r.start, r.end, ctx);
        continue;
      }
      if (r.type === R_PERSIST && ctx.list) { const into: Txt[] = []; fromList.push(into); ctx.into = into; textType = -1; persistIds.push(u32(s, r.start)); }
      else if (r.type === R_TXTYPE) textType = u32(s, r.start);
      else if ((r.type === R_CHARS || r.type === R_BYTES) && ctx.into) take(r, ctx.into);
    }
  };
  const cur = currentPersist(cfb, s);
  const docAt = cur ? cur.map.get(cur.doc)! : -1;
  if (cur && docAt + 8 <= s.length && u16(s, docAt + 2) === 0x03e8) {
    // 가장 새 판: 문서 기록의 글자 목록이 가리키는 장만, 그 장의 가장 새 위치에서 읽는다(지우거나 고치기 전 판은 건너뛴다).
    const dlen = u32(s, docAt + 4);
    walk(docAt + 8, Math.min(s.length, docAt + 8 + dlen), { into: null, list: false });
    for (const id of persistIds) {
      const at = cur.map.get(id);
      const into: Txt[] = [];
      fromSlides.push(into);
      if (at === undefined || at + 8 > s.length || u16(s, at + 2) !== R_SLIDE) continue;
      textType = -1;
      walk(at + 8, Math.min(s.length, at + 8 + u32(s, at + 4)), { into, list: false });
    }
  } else {
    walk(0, s.length, { into: null, list: false });
  }
  // 장 수: 글자 목록이 있으면 그것(순서가 맞다), 없으면 장 본문.
  const n = fromList.length || fromSlides.length;
  const slides: PptSlide[] = [];
  for (let i = 0; i < n; i++) {
    const seen = new Set<string>();
    const all = [...(fromList[i] ?? []), ...(fromSlides[i] ?? [])].filter((t) => {
      const k = t.lines.join('\n');
      if (seen.has(k)) return false;
      seen.add(k);
      return true;
    });
    const titleAt = all.findIndex((t) => t.title);
    const title = titleAt >= 0 ? all[titleAt].lines.join(' ') : '';
    const lines = all.filter((_, k) => k !== titleAt).flatMap((t) => t.lines);
    slides.push({ title, lines });
  }
  if (!slides.some((x) => x.title || x.lines.length)) throw new LegacyError('broken', t("읽을 글자가 없어요"));
  return slides;
}
