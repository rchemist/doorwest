// PDF 가리기: 번호가 있는 쪽을 이미지로 굳히고 번호 자리에 검은 상자를 그린다.
// 글자 조각을 지우는 것은 pdf-lib로 확실하지 않으므로, 쪽 전체를 새 쪽(그림 한 장)으로 바꿔 보이지 않는 글자층까지 없앤다.
// 번호 원문은 로그·화면에 남기지 않는다(개수와 쪽 번호만).
import type { PDFDocumentProxy } from 'pdfjs-dist';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';
import { PDFDocument } from 'pdf-lib';
import { findPii, maskPii, type PiiFinding } from './pii-find';
import { relockPdf, unlockPdf } from './pdf-lock';
import { purgeRedactedPages, replacePageWithJpeg } from './pdf-redact-core';

/** 쪽 좌표(배율 1, 왼쪽 위 원점, pt)의 가릴 상자. */
export type RedactBox = { x: number; y: number; w: number; h: number };
export type PagePii = { page: number; findings: PiiFinding[]; boxes: RedactBox[] };

type Span = { start: number; end: number; left: number; right: number; y: number; h: number };

/** 문서 전체에서 개인정보를 찾는다. 쪽마다 번호 위치(상자)까지 돌려준다. 찾은 쪽만 담는다. */
export async function findPdfPii(pdf: PDFDocumentProxy): Promise<PagePii[]> {
  const out: PagePii[] = [];
  for (let p = 1; p <= pdf.numPages; p++) {
    const page = await pdf.getPage(p);
    const vp = page.getViewport({ scale: 1 });
    const tc = await page.getTextContent();
    let text = '';
    const spans: Span[] = [];
    for (const raw of tc.items as unknown[]) {
      const it = raw as Partial<{ str: unknown; width: unknown; height: unknown; transform: unknown; hasEOL: unknown }> | null;
      if (!it || typeof it.str !== 'string' || typeof it.width !== 'number' || typeof it.height !== 'number' || !Array.isArray(it.transform)) continue;
      if (it.str) {
        const [x1, y1] = vp.convertToViewportPoint(it.transform[4], it.transform[5]);
        const [x2, y2] = vp.convertToViewportPoint(it.transform[4] + it.width, it.transform[5]);
        spans.push({ start: text.length, end: text.length + it.str.length, left: Math.min(x1, x2), right: Math.max(x1, x2), y: Math.max(y1, y2), h: Math.max(1, it.height) });
        text += it.str;
      }
      if (it.hasEOL) text += '\n';
    }
    const findings = findPii(text);
    if (!findings.length) continue;
    const boxes: RedactBox[] = [];
    for (const f of findings) {
      const masked = [...maskPii(f)];
      const orig = [...f.text];
      for (const s of spans) {
        if (s.end <= f.start || s.start >= f.end) continue;
        // 이 글자 조각 안에서 가려질 글자의 가장 왼쪽·오른쪽 위치
        let lo = Infinity, hi = -Infinity;
        for (let k = 0; k < orig.length; k++) {
          if (masked[k] === orig[k]) continue;
          const g = f.start + k;
          if (g < s.start || g >= s.end) continue;
          lo = Math.min(lo, g); hi = Math.max(hi, g + 1);
        }
        if (lo === Infinity) continue;
        const len = s.end - s.start, w = s.right - s.left;
        const x0 = s.left + ((lo - s.start) / len) * w, x1 = s.left + ((hi - s.start) / len) * w;
        boxes.push({ x: x0 - 1, y: s.y - s.h * 1.05, w: x1 - x0 + 2, h: s.h * 1.35 });
      }
    }
    if (boxes.length) out.push({ page: p, findings, boxes });
  }
  return out;
}

const MAX_SIDE = 8192; // 캔버스 한 변 상한(px)
const SCALE = 2; // 굳힌 쪽 그림 배율(글자가 읽히는 정도, 쪽당 수백 KB)

/** 찾은 쪽을 그림 쪽으로 바꾼 PDF 바이트. 원본은 평문이어야 한다(암호 문서는 먼저 pdf-lock.ts로 푼다). */
export async function redactPdf(bytes: Uint8Array, pdf: PDFDocumentProxy, found: PagePii[]): Promise<Uint8Array> {
  const doc = await PDFDocument.load(bytes, { updateMetadata: false });
  const removed: Awaited<ReturnType<typeof replacePageWithJpeg>>[] = [];
  for (const f of found) {
    const page = await pdf.getPage(f.page);
    const base = page.getViewport({ scale: 1 });
    const k = Math.min(SCALE, MAX_SIDE / Math.max(base.width, base.height, 1)); // 아주 큰 쪽은 캔버스 한계 안으로 배율을 낮춘다
    const vp = page.getViewport({ scale: k });
    const canvas = document.createElement('canvas');
    canvas.width = Math.ceil(vp.width);
    canvas.height = Math.ceil(vp.height);
    await page.render({ canvas, viewport: vp }).promise;
    const ctx = canvas.getContext('2d')!;
    ctx.fillStyle = '#000';
    for (const b of f.boxes) ctx.fillRect(b.x * k, b.y * k, b.w * k, b.h * k);
    const blob: Blob = await new Promise((res, rej) => canvas.toBlob((x) => (x ? res(x) : rej(new Error('toBlob'))), 'image/jpeg', 0.9));
    removed.push(await replacePageWithJpeg(doc, f.page - 1, new Uint8Array(await blob.arrayBuffer()), vp.width / k, vp.height / k));
    canvas.width = canvas.height = 0; // 비트맵 메모리를 바로 돌려준다
  }
  purgeRedactedPages(doc, removed); // 떼어낸 쪽의 원본 내용이 파일에 남지 않게 정리한다
  return doc.save({ useObjectStreams: false });
}

/** 보내기 전 점검용: 작업 사본 PDF(암호 문서면 암호도)를 열어 번호를 찾고, 가린 사본을 만들 함수를 돌려준다. 끝나면 close()를 부른다. */
export async function checkPdf(bytes: Uint8Array, password?: string) {
  const plain = password !== undefined ? await unlockPdf(bytes, password) : bytes;
  const task = getDocument({ data: plain.slice() });
  const pdf = await task.promise;
  const found = await findPdfPii(pdf);
  return {
    findings: found.flatMap((f) => f.findings),
    pages: found.map((f) => f.page),
    /** 찾은 쪽을 굳힌 PDF. 암호 문서면 같은 암호로 다시 잠근다. */
    async masked(): Promise<Uint8Array> {
      const out = await redactPdf(plain, pdf, found);
      return password !== undefined ? relockPdf(out, password, bytes) : out;
    },
    close: () => { void task.destroy(); },
  };
}
