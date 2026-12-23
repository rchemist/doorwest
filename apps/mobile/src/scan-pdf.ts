// 종이 스캔의 순수 부분: 쪽마다 JPEG 한 장을 그대로 PDF 쪽에 넣는다(다시 인코딩하지 않는다).
// 인식한 글 줄이 있으면 보이지 않는 글자 층(pdf-glyphless.ts)으로 얹어 선택·검색·뽑기가 되게 한다.
// 네이티브·화면 연결은 scan.ts가 맡는다. 이 파일은 node 시험(fixtures/scan-pdf.test.mjs)이 그대로 불러 쓴다.
import { PDFDocument, PDFName, type PDFRef } from 'pdf-lib';
import { astralCids, drawInvisibleLines, makeGlyphlessFont, OCR_FONT_KEY } from './pdf-glyphless.ts';
import { t } from './i18n.ts';
import type { OcrLine } from './scan-native.ts';

/** A4(pt). 쪽은 이 안에 JPEG 비율을 지켜 들어간다. */
export const A4_W = 595.28;
export const A4_H = 841.89;

/** 스캔 PDF 한 쪽: JPEG 그대로, 또는 JPEG와 그 쪽에서 인식한 글 줄(0~1 상자, 왼쪽 위 원점). */
export type ScanPdfPage = Uint8Array | { jpeg: Uint8Array; lines?: OcrLine[] };

/** JPEG 크기를 A4(세로 사진은 세로 A4, 가로 사진은 가로 A4) 안에 비율 그대로 맞춘 쪽 크기(pt). 작은 사진도 A4 상자에 닿을 때까지 키운다. */
export function fitA4(w: number, h: number): { width: number; height: number } {
  const [bw, bh] = w > h ? [A4_H, A4_W] : [A4_W, A4_H];
  const k = Math.min(bw / w, bh / h);
  return { width: w * k, height: h * k };
}

/** 스캔 PDF 이름: `스캔_2026-11-24.pdf` (날짜는 기기 달력 기준). en 로케일에서는 `Scan_…`으로 만든다. */
export function scanName(d: Date): string {
  const p = (n: number) => String(n).padStart(2, '0');
  const stem = `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}.pdf`;
  return t("스캔_{stem}", { stem });
}

/** JPEG들(쪽 순서)을 한 PDF로 만든다. 한 장도 없으면 오류. 줄이 있는 쪽에는 보이지 않는 글자 층을 얹는다. */
export async function jpegsToPdf(pages: Array<ScanPdfPage>): Promise<Uint8Array> {
  if (pages.length === 0) throw new Error(t("스캔한 쪽이 없습니다"));
  const pdf = await PDFDocument.create();
  // 비 BMP 글자를 먼저 모은다(글꼴의 ToUnicode가 글자마다 자기 CID를 알아야 한다).
  const astralChars: string[] = [];
  for (const page of pages) {
    for (const line of page instanceof Uint8Array ? [] : (page.lines ?? [])) {
      for (const ch of line.text) if (ch.codePointAt(0)! > 0xffff) astralChars.push(ch);
    }
  }
  const astral = astralCids(astralChars);
  let ocrFont: PDFRef | null = null; // 줄이 있는 첫 쪽에서 한 번만 만든다
  for (const page of pages) {
    const jpeg = page instanceof Uint8Array ? page : page.jpeg;
    const lines = page instanceof Uint8Array ? undefined : page.lines;
    const img = await pdf.embedJpg(jpeg);
    const { width, height } = fitA4(img.width, img.height);
    const pdfPage = pdf.addPage([width, height]);
    pdfPage.drawImage(img, { x: 0, y: 0, width, height });
    if (lines && lines.length > 0) {
      if (!ocrFont) ocrFont = makeGlyphlessFont(pdf.context, astral);
      pdfPage.node.setFontDictionary(OCR_FONT_KEY, ocrFont);
      drawInvisibleLines(pdfPage, lines, width, height, OCR_FONT_KEY, astral);
    }
  }
  return pdf.save();
}
