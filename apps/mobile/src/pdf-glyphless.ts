// OCR 보이지 않는 글자 층이 쓰는 글리프 없는 글꼴과 그리기 연산.
// 스캔 PDF(scan-pdf.ts)가 쪽 그림 위에 인식한 글 줄을 `3 Tr`(보이지 않음)로 얹을 때 쓴다.
// 글꼴은 Tesseract·OCRmyPDF와 같은 구성의 "글리프 없는 Type0 글꼴"로, 진짜 한글 글꼴을 끼우지 않고
// 한국어·라틴·한자 등 모든 글자를 추출기에 돌려준다:
//   - CIDFontType2 + 직접 만든 아주 작은 TrueType(빈 글리프 2개: .notdef, 빈 사각), CIDToGIDMap으로
//     모든 CID를 빈 글리프 1번으로 보낸다(그려도 아무것도 없다).
//   - Encoding은 Identity-H: 글자를 UTF-16BE 부호 하나가 곧 CID인 2바이트로 쓴다.
//   - 비 BMP 글자(한자 확장·이모지 따위)는 글자마다 자기만의 CID를 서로게트 영역(D800~DFFF, BMP 글자가
//     쓰지 않는 자리)에서 받고, ToUnicode의 bfchar가 그 CID에 원 글자(UTF-16BE 4바이트)를 돌려준다.
//     한 문서에 2048자까지. 짝 잃은 서로게트·넘친 글자는 U+FFFD로 적는다.
//   - /W로 모든 CID의 폭을 1000으로 고정하고, 줄 상자 폭에 맞춰 Tz(가로 늘임)로 맞춘다.
// 이 파일은 node 시험(fixtures/scan-pdf.test.mjs)이 그대로 불러 쓴다.
import {
  PDFOperator,
  PDFOperatorNames,
  PDFHexString,
  PDFName,
  PDFNumber,
  PDFString,
  type PDFContext,
  type PDFPage,
  type PDFRef,
} from 'pdf-lib';
import type { OcrLine } from './scan-native.ts';

/** 글꼴 리소스 이름(쪽 자원 /Font 안의 키). */
export const OCR_FONT_KEY = PDFName.of('DwOcr');

/** 내려선(baseline)을 줄 상자 아래에서 올릴 비율. 일반 글꼴의 내리움(내려서에서 아래) 여유와 비슷하다. */
const BASELINE_UP = 0.25;

// --- 아주 작은 TrueType: 빈 글리프 2개(.notdef, 1번). 표 전체를 직접 만든다. ---

function pad4(n: number): number {
  return (n + 3) & ~3;
}

/** 표 체크섬: 4바이트씩 더한 나머지(2^32). 끝이 4의 배수가 아니면 0으로 채워 더한다. */
function tableChecksum(data: Uint8Array): number {
  let sum = 0;
  for (let i = 0; i < data.length; i += 4) {
    const b0 = data[i];
    const b1 = i + 1 < data.length ? data[i + 1] : 0;
    const b2 = i + 2 < data.length ? data[i + 2] : 0;
    const b3 = i + 3 < data.length ? data[i + 3] : 0;
    sum = (sum + (((b0 << 24) | (b1 << 16) | (b2 << 8) | b3) >>> 0)) >>> 0;
  }
  return sum;
}

function headTable(): Uint8Array {
  const b = new Uint8Array(54); // checkSumAdjustment는 조립 뒤에 채운다
  const v = new DataView(b.buffer);
  v.setUint32(0, 0x00010000); // version 1.0
  v.setUint32(4, 0x00010000); // fontRevision
  v.setUint32(12, 0x5f0f3cf5); // magicNumber
  v.setUint16(16, 0x0003); // flags: 아래선·왼편 x=0
  v.setUint16(18, 1000); // unitsPerEm — PDF 폰트 행렬이 1/1000이 되는 값
  v.setInt16(36, 0); // xMin
  v.setInt16(38, 0); // yMin
  v.setInt16(40, 1000); // xMax
  v.setInt16(42, 1000); // yMax
  v.setUint16(46, 8); // lowestRecPPEM
  v.setInt16(50, 0); // indexToLocFormat = 짧은 loca
  return b;
}

function hheaTable(): Uint8Array {
  const b = new Uint8Array(36);
  const v = new DataView(b.buffer);
  v.setUint32(0, 0x00010000);
  v.setInt16(4, 1000); // ascender
  v.setInt16(6, 0); // descender
  v.setUint16(10, 1000); // advanceWidthMax
  v.setInt16(16, 1000); // xMaxExtent
  v.setInt16(18, 1); // caretSlopeRise
  v.setUint16(34, 2); // numOfLongHorMetrics
  return b;
}

function maxpTable(): Uint8Array {
  const b = new Uint8Array(32);
  const v = new DataView(b.buffer);
  v.setUint32(0, 0x00010000);
  v.setUint16(4, 2); // numGlyphs: 0번 .notdef, 1번 빈 글리프
  v.setUint16(14, 2); // maxZones
  return b;
}

function hmtxTable(): Uint8Array {
  const b = new Uint8Array(8); // 두 글리프 모두 [폭 1000, 왼편 0]
  const v = new DataView(b.buffer);
  v.setUint16(0, 1000);
  v.setUint16(2, 0);
  v.setUint16(4, 1000);
  v.setUint16(6, 0);
  return b;
}

/** 글리프 없는 TrueType 252바이트. 글리프 데이터는 없고(loca가 전부 0) 그려도 아무것도 남지 않는다. */
function glyphlessTtf(): Uint8Array {
  const tables = [
    { tag: 'glyf', data: new Uint8Array(4) },
    { tag: 'head', data: headTable() },
    { tag: 'hhea', data: hheaTable() },
    { tag: 'hmtx', data: hmtxTable() },
    { tag: 'loca', data: new Uint8Array(6) },
    { tag: 'maxp', data: maxpTable() },
  ].sort((a, b) => (a.tag < b.tag ? -1 : 1));

  const num = tables.length;
  let pow = 1;
  let entrySelector = 0;
  while (pow * 2 <= num) {
    pow *= 2;
    entrySelector += 1;
  }
  const searchRange = pow * 16;
  const size = 12 + 16 * num + tables.reduce((s, t) => s + pad4(t.data.length), 0);
  const font = new Uint8Array(size);
  const v = new DataView(font.buffer);
  v.setUint32(0, 0x00010000); // sfnt version
  v.setUint16(4, num);
  v.setUint16(6, searchRange);
  v.setUint16(8, entrySelector);
  v.setUint16(10, num * 16 - searchRange);

  let off = 12 + 16 * num;
  let headAt = -1;
  tables.forEach((t, i) => {
    const at = 12 + 16 * i;
    for (let c = 0; c < 4; c++) font[at + c] = t.tag.charCodeAt(c);
    v.setUint32(at + 4, tableChecksum(t.data));
    v.setUint32(at + 8, off);
    v.setUint32(at + 12, t.data.length);
    font.set(t.data, off);
    if (t.tag === 'head') headAt = off;
    off += pad4(t.data.length);
  });

  // head.checkSumAdjustment: 글꼴 전체 체크섬이 0xB1B0AFBA가 되게 보정하고, head 표 체크섬을 다시 쓴다
  const adjustment = (0xb1b0afba - tableChecksum(font)) >>> 0;
  // 디렉터리의 head 체크섬은 checkSumAdjustment가 0인 채로 계산한 값이어야 하므로(OpenType 규약) 다시 쓰지 않는다.
  v.setUint32(headAt + 8, adjustment);
  return font;
}

let ttfCache: Uint8Array | null = null;

/**
 * ToUnicode CMap: 코드 공간 <0000>~<FFFF>, BMP 글자는 CID → 같은 유니코드(항등, 서로게트 영역 제외),
 * 비 BMP 글자는 자기 CID(D800~) → 원 글자(UTF-16BE 4바이트).
 */
function toUnicodeCmap(astral: Map<string, number>): string {
  let cmap = `/CIDInit /ProcSet findresource begin
12 dict begin
begincmap
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def
/CMapName /Adobe-Identity-UCS def
/CMapType 2 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
2 beginbfrange
<0000> <D7FF> <0000>
<E000> <FFFF> <E000>
endbfrange
`;
  if (astral.size > 0) {
    cmap += `${astral.size} beginbfchar\n`;
    for (const [ch, cid] of astral) cmap += `<${cid.toString(16).padStart(4, '0')}> <${utf16beHex(ch)}>\n`;
    cmap += 'endbfchar\n';
  }
  cmap += `endcmap
CMapName currentdict /CMap defineresource pop
end
end`;
  return cmap;
}

/**
 * 문서에 글리프 없는 Type0 글꼴 한 벌을 만들고 Type0 사전의 참조를 돌려준다.
 * 문서마다 한 번만 부른다(줄이 있는 쪽이 하나라도 있을 때만). astral은 이 문서에 나온
 * 비 BMP 글자 목록이다.
 */
export function makeGlyphlessFont(ctx: PDFContext, astral: Map<string, number>): PDFRef {
  if (!ttfCache) ttfCache = glyphlessTtf();

  const fontFileRef = ctx.register(ctx.flateStream(ttfCache, { Length1: ttfCache.length }));

  // CIDToGIDMap: 65536개 CID 전부를 빈 글리프 1번(GID 1)으로
  const gidMap = new Uint8Array(2 * 65536);
  for (let i = 0; i < 65536; i++) gidMap[2 * i + 1] = 1;
  const cidToGidRef = ctx.register(ctx.flateStream(gidMap));

  const toUnicodeRef = ctx.register(ctx.flateStream(toUnicodeCmap(astral)));

  const fontDescriptorRef = ctx.register(
    ctx.obj({
      Type: 'FontDescriptor',
      FontName: PDFName.of('DwGlyphless'),
      Flags: 4, // 기호 글꼴
      FontBBox: [0, 0, 1000, 1000],
      ItalicAngle: 0,
      Ascent: 1000,
      Descent: 0,
      CapHeight: 1000,
      StemV: 0,
      FontFile2: fontFileRef,
    }),
  );

  const cidFontRef = ctx.register(
    ctx.obj({
      Type: 'Font',
      Subtype: 'CIDFontType2',
      BaseFont: PDFName.of('DwGlyphless'),
      CIDSystemInfo: ctx.obj({
        Registry: PDFString.of('Adobe'),
        Ordering: PDFString.of('Identity'),
        Supplement: 0,
      }),
      FontDescriptor: fontDescriptorRef,
      DW: 1000,
      W: [0, 65535, 1000], // CID 0~65535의 폭을 1000으로 고정
      CIDToGIDMap: cidToGidRef,
    }),
  );

  return ctx.register(
    ctx.obj({
      Type: 'Font',
      Subtype: 'Type0',
      BaseFont: PDFName.of('DwGlyphless'),
      Encoding: PDFName.of('Identity-H'),
      DescendantFonts: [cidFontRef],
      ToUnicode: toUnicodeRef,
    }),
  );
}

// --- 줄 그리기 ---

/** 줄 글에서 제어 글자는 띄어쓰기로 바꾼다(추출 글에 제어 글자가 들어가지 않게). */
function sanitize(text: string): string {
  return text.replace(/[\u0000-\u001f\u007f]/g, ' ').trim();
}

/** 한 문서에서 비 BMP 글자에 줄 수 있는 CID 수: 서로게트 영역(D800~DFFF)은 BMP 글자가 쓰지 않으므로 통째로 쓴다. */
const ASTRAL_CID_BASE = 0xd800;
const ASTRAL_CID_MAX = 0x800;

/** 문서에 나오는 비 BMP 글자마다 자기만의 CID(D800부터)를 준다. 같은 글자는 한 번만. 2048자를 넘는 나머지는 줄 글에서 U+FFFD로 대신한다. */
export function astralCids(chars: Iterable<string>): Map<string, number> {
  const map = new Map<string, number>();
  for (const ch of chars) {
    if (map.has(ch) || map.size >= ASTRAL_CID_MAX) continue;
    map.set(ch, ASTRAL_CID_BASE + map.size);
  }
  return map;
}

/** 글 하나(비 BMP 포함)의 UTF-16BE 16진수: '𠮷' → 'd842dfbb'. */
function utf16beHex(ch: string): string {
  let hex = '';
  for (let i = 0; i < ch.length; i++) hex += ch.charCodeAt(i).toString(16).padStart(4, '0');
  return hex;
}

/** 줄 글을 CID 16진수열로(글자 하나 = CID 하나). 비 BMP 글자는 astral이 준 자기 CID, 짝 잃은 서로게트·표에 없는 글자는 U+FFFD. */
function textToCid(text: string, astral: Map<string, number>): { hex: string; count: number } {
  let hex = '';
  let count = 0;
  for (const ch of text) { // 코드 포인트 단위: 짝 잃은 서로게트도 한 글자로 나온다
    let cid: number;
    if (ch.length === 2) cid = astral.get(ch) ?? 0xfffd;
    else {
      const unit = ch.charCodeAt(0);
      cid = unit >= 0xd800 && unit < 0xe000 ? 0xfffd : unit;
    }
    hex += cid.toString(16).padStart(4, '0');
    count += 1;
  }
  return { hex, count };
}

/**
 * 인식한 글 줄을 쪽 위에 보이지 않게(3 Tr) 그린다. 좌표는 쪽 이미지 기준 0~1(왼쪽 위 원점)을
 * 이 쪽(pt, 왼쪽 아래 원점)에 옮긴 값: 가로 x·폭은 쪽 폭, 세로는 쪽 높이에 곱한다.
 * 글자 크기는 줄 상자 높이, 내려선은 상자 아래에서 1/4 위, Tz로 전체 폭이 상자 폭과 같게 한다.
 */
export function drawInvisibleLines(
  page: PDFPage,
  lines: OcrLine[],
  pageW: number,
  pageH: number,
  fontKey: PDFName,
  astral: Map<string, number> = new Map(),
): void {
  const ops: PDFOperator[] = [];
  for (const line of lines) {
    const text = sanitize(line.text);
    const size = line.h * pageH; // 글자 크기 = 줄 상자 높이
    const w = line.w * pageW;
    if (!text || !(size > 0) || !(w > 0)) continue;
    const { hex, count } = textToCid(text, astral);
    const x = line.x * pageW;
    const baseline = pageH - (line.y + line.h) * pageH + size * BASELINE_UP;
    const tz = (w / count) / size * 100; // 부호(CID) 하나의 폭에 Tz를 곱해 상자 폭에 맞춘다
    ops.push(
      PDFOperator.of(PDFOperatorNames.BeginText),
      PDFOperator.of(PDFOperatorNames.SetFontAndSize, [fontKey, PDFNumber.of(size)]),
      PDFOperator.of(PDFOperatorNames.SetTextRenderingMode, [PDFNumber.of(3)]),
      PDFOperator.of(PDFOperatorNames.SetTextHorizontalScaling, [PDFNumber.of(tz)]),
      PDFOperator.of(PDFOperatorNames.MoveText, [PDFNumber.of(x), PDFNumber.of(baseline)]),
      PDFOperator.of(PDFOperatorNames.ShowText, [PDFHexString.of(hex)]),
      PDFOperator.of(PDFOperatorNames.EndText),
    );
  }
  // 글자 상태(Tr 3·Tz)가 이 쪽에 이어 붙는 내용으로 새지 않게 q…Q로 감싼다
  if (ops.length > 0) page.pushOperators(PDFOperator.of(PDFOperatorNames.PushGraphicsState), ...ops, PDFOperator.of(PDFOperatorNames.PopGraphicsState));
}
