// 사본 붙여 보내기의 순수 부분: 가리기 좌표 변환, 줄이기 크기, PDF 뒤에 이미지 쪽 덧붙이기.
// 화면(가리기 단계)은 attach.ts가 맡는다. 이 파일은 node 시험(fixtures/attach-pdf.test.mjs)이 그대로 불러 쓴다.
import { PDFDocument } from 'pdf-lib';
import { fitA4 } from './scan-pdf.ts';

/** 사본 이미지의 긴 변 상한(px)과 JPEG 품질. 가린 칸은 이 크기로 줄인 뒤에 굽는다. */
export const ATTACH_MAX_SIDE = 1800;
export const ATTACH_JPEG_QUALITY = 0.85;

/** 이미지 크기 비율의 사각형(0~1). 화면 크기와 무관하게 같은 자리를 가리킨다. */
export type NormRect = { x: number; y: number; w: number; h: number };

/** 이만큼보다 작은 끌기(그림 폭·높이 대비)는 가리개로 치지 않는다. */
export const MIN_BOX = 0.02;

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));

/** 긴 변을 maxSide 이하로 줄인 크기. 이미 작으면 그대로(키우지 않는다). */
export function attachSize(w: number, h: number, maxSide = ATTACH_MAX_SIDE): { w: number; h: number } {
  const k = Math.min(1, maxSide / Math.max(w, h));
  return { w: Math.max(1, Math.round(w * k)), h: Math.max(1, Math.round(h * k)) };
}

/**
 * 화면에서 끈 두 점(그림 상자 안쪽 좌표, CSS px)을 그림 비율 사각형으로 바꾼다.
 * 점 순서와 무관하고 그림 밖으로 나간 부분은 잘라낸다. 너무 작으면 null.
 */
export function dragToNorm(ax: number, ay: number, bx: number, by: number, dispW: number, dispH: number): NormRect | null {
  if (!(dispW > 0) || !(dispH > 0)) return null;
  const x0 = clamp01(Math.min(ax, bx) / dispW), x1 = clamp01(Math.max(ax, bx) / dispW);
  const y0 = clamp01(Math.min(ay, by) / dispH), y1 = clamp01(Math.max(ay, by) / dispH);
  const r = { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
  return r.w < MIN_BOX || r.h < MIN_BOX ? null : r;
}

/** 비율 사각형을 outW×outH 픽셀 사각형으로. 가장자리는 바깥으로 올려(floor/ceil) 틈이 남지 않게 한다. */
export function normToPixels(r: NormRect, outW: number, outH: number): { x: number; y: number; w: number; h: number } {
  const E = 1e-6; // 부동소수 찌꺼기(100.0000001)가 한 픽셀을 더 먹지 않게
  const x0 = Math.max(0, Math.floor(r.x * outW + E)), y0 = Math.max(0, Math.floor(r.y * outH + E));
  const x1 = Math.min(outW, Math.ceil((r.x + r.w) * outW - E)), y1 = Math.min(outH, Math.ceil((r.y + r.h) * outH - E));
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

// 일반 pdf-lib과 암호 포크(@cantoo/pdf-lib)가 같이 만족하는 쪽 붙이기 모양.
type PagePdf = {
  embedJpg(b: Uint8Array): Promise<any>; // eslint-disable-line @typescript-eslint/no-explicit-any
  addPage(size: [number, number]): { drawImage(img: any, o: { x: number; y: number; width: number; height: number }): void }; // eslint-disable-line @typescript-eslint/no-explicit-any
};
async function addJpegPages(pdf: PagePdf, jpegs: Uint8Array[]): Promise<void> {
  for (const bytes of jpegs) {
    const img = await pdf.embedJpg(bytes);
    const { width, height } = fitA4(img.width, img.height);
    const page = pdf.addPage([width, height]);
    page.drawImage(img, { x: 0, y: 0, width, height });
  }
}

/** 원본 PDF 바이트 뒤에 JPEG들을 쪽으로 붙인다(쪽 순서 그대로, 쪽 크기는 비율을 지킨 A4 안). 원본 쪽은 바꾸지 않는다.
 *  암호 PDF면 password를 준다: pdf-lib은 새 쪽 스트림을 암호화하지 못하므로, 암호 포크(@cantoo/pdf-lib)로
 *  암호를 푼 채 한 번에 붙이고 같은 암호로 다시 잠근다(pdf-lock.ts와 같은 방식). */
export async function appendImagePages(pdfBytes: Uint8Array, jpegs: Uint8Array[], password?: string): Promise<Uint8Array> {
  if (jpegs.length === 0) return pdfBytes;
  if (password !== undefined) {
    const { PDFDocument: Locked } = await import('@cantoo/pdf-lib');
    const pdf = await Locked.load(pdfBytes, { password, updateMetadata: false });
    await addJpegPages(pdf, jpegs);
    pdf.encrypt({
      userPassword: password,
      ownerPassword: password,
      permissions: { printing: 'highResolution', modifying: true, copying: true, annotating: true, fillingForms: true, contentAccessibility: true, documentAssembly: true },
    });
    return pdf.save();
  }
  const pdf = await PDFDocument.load(pdfBytes, { ignoreEncryption: true });
  await addJpegPages(pdf, jpegs);
  return pdf.save();
}
