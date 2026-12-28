// PDF 고친 내용을 파일에 굽기: 화면 좌표 → PDF 좌표, 암호 풀기·다시 잠그기, 쓰기, 가리기.
// 화면 상태에 기대지 않는다. 폰(pdf-edit.ts)과 PC 앱이 함께 쓴다.
import type { FieldEdit, FormFontKind, SignPlacement, TextPlacement, WriteResult } from './pdf-write';
import type { RedactBox } from './pdf-redact';

type Viewport = { convertToPdfPoint(x: number, y: number): number[] };
type PlacedImage = { page: number; x: number; y: number; w: number; h: number; sign: { bytes: Uint8Array; fmt?: 'png' | 'jpg' } };
type PlacedText = { page: number; x: number; y: number; size: number; text: string };

/** 화면(배율 1, 왼쪽 위 원점)의 그림 자리 → PDF 사용자 공간. 왼쪽 아래 모서리를 옮기고 회전된 쪽은 같은 각도로 돌린다. */
export function signPlacement(p: PlacedImage, vp: Viewport, rotate: number): SignPlacement {
  const [x, y] = vp.convertToPdfPoint(p.x, p.y + p.h);
  return { page: p.page, x, y, w: p.w, h: p.h, rotate, png: p.sign.bytes, fmt: p.sign.fmt };
}

/** 글상자의 왼쪽 위 자리 → PDF 사용자 공간. 바닥선은 상자 위에서 대략 0.85 내려온 곳으로 본다(Noto의 오름·내림 어림). */
export function textPlacement(b: PlacedText, vp: Viewport, rotate: number): TextPlacement {
  const [x, y] = vp.convertToPdfPoint(b.x, b.y + b.size * 0.85);
  return { page: b.page, x, y, size: b.size, text: b.text, rotate };
}

/** 한자만 있는 글을 어느 글꼴로 먼저 시도할지 — 앱 언어로 정한다. */
export const hanOrderFor = (locale: string): FormFontKind[] =>
  locale === 'ja' ? ['jp', 'sc', 'tc', 'kr']
    : locale === 'zh-Hant' ? ['tc', 'sc', 'jp', 'kr']
    : locale === 'zh-Hans' ? ['sc', 'tc', 'jp', 'kr']
    : ['kr', 'sc', 'tc', 'jp'];

export async function bakePdf(o: {
  src: Uint8Array;
  password: string | undefined;
  edits: FieldEdit[];
  signs: SignPlacement[];
  texts: TextPlacement[];
  /** 가릴 상자: 쪽 번호(1부터) → 화면 좌표(배율 1) 상자. */
  redactPages: Map<number, RedactBox[]>;
  font: (kind: FormFontKind) => Promise<Uint8Array>;
  hanOrder: FormFontKind[];
}): Promise<WriteResult> {
  const { src, password, edits, signs, texts, redactPages, font, hanOrder } = o;
  const { writePdf } = await import('./pdf-write'); // pdf-lib·fontkit은 저장할 때만 불러온다.
  // 암호 문서: 아는 암호로 풀어 고친 뒤 같은 암호로 다시 잠근다. 암호 없이 열리지만 제한(소유자 암호)만
  // 걸린 문서는 빈 암호로 풀고, 고친 사본은 제한 없이 둔다.
  let plain = src;
  if (password !== undefined) plain = await (await import('./pdf-lock')).unlockPdf(src, password);
  let res: WriteResult;
  try {
    res = await writePdf(plain, edits, signs, texts, font, hanOrder);
  } catch (e) {
    // pdf-lib의 EncryptedPDFError는 압축 빌드에서 이름이 지워지므로 문구로 가린다.
    if (!/is encrypted/.test(String((e as Error | null)?.message)) || password !== undefined) throw e;
    res = await writePdf(await (await import('./pdf-lock')).unlockPdf(src, ''), edits, signs, texts, font, hanOrder);
  }
  if (redactPages.size) {
    // 고친 것까지 적은 뒤 가린 쪽을 굳힌다(서명·글상자도 그림 안에 함께 남는다).
    const { redactPdf } = await import('./pdf-redact');
    const { getDocument } = await import('pdfjs-dist/legacy/build/pdf.mjs');
    const task = getDocument({ data: res.bytes.slice() });
    try {
      const proxy = await task.promise;
      const found = [...redactPages].map(([page, boxes]) => ({ page, findings: [], boxes }));
      res = { ...res, bytes: await redactPdf(res.bytes, proxy, found) };
    } finally { void task.destroy(); }
  }
  if (password !== undefined) res = { ...res, bytes: await (await import('./pdf-lock')).relockPdf(res.bytes, password, src) };
  return res;
}
