// 지금 상태를 원본에 구워 저장 바이트를 만든다. 실제 쓰기·암호·가리기는 폰 앱과 같은 모듈(pdf-bake.ts)이다.
import { bakePdf, hanOrderFor, signPlacement, textPlacement } from '../../../mobile/src/pdf-bake';
import type { FieldEdit, FormFontKind, WriteResult } from '../../../mobile/src/pdf-write';
import type { RedactBox } from '../../../mobile/src/pdf-redact';
import type { DocState } from './pdf-doc';

export type FieldKind = 'text' | 'check' | 'radio';
export type PageGeom = { rotate: number; viewport: { convertToPdfPoint(x: number, y: number): number[] } };

export async function buildPdf(o: {
  base: Uint8Array;
  password: string | undefined;
  state: DocState;
  kinds: ReadonlyMap<string, FieldKind>;
  /** 쪽(0부터)의 배율 1 viewport. */
  page(i: number): Promise<PageGeom>;
  font(kind: FormFontKind): Promise<Uint8Array>;
  locale: string;
}): Promise<WriteResult> {
  const edits: FieldEdit[] = [];
  for (const [name, v] of o.state.values) {
    const kind = o.kinds.get(name);
    if (kind === 'text') edits.push({ kind, name, value: String(v) });
    else if (kind === 'check') edits.push({ kind, name, on: v === true });
    else if (kind === 'radio') edits.push({ kind, name, value: String(v) });
  }
  const signs = [];
  const texts = [];
  const redactPages = new Map<number, RedactBox[]>();
  for (const item of o.state.items) {
    if (item.kind === 'redact') {
      const list = redactPages.get(item.page + 1) ?? [];
      list.push({ x: item.x, y: item.y, w: item.w, h: item.h });
      redactPages.set(item.page + 1, list);
      continue;
    }
    const g = await o.page(item.page);
    if (item.kind === 'sign') signs.push(signPlacement(item, g.viewport, g.rotate));
    else texts.push(textPlacement(item, g.viewport, g.rotate));
  }
  return bakePdf({
    src: o.base,
    password: o.password,
    edits,
    signs,
    texts,
    redactPages,
    font: o.font,
    hanOrder: hanOrderFor(o.locale),
  });
}
