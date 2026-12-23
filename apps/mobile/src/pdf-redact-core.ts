// PDF 가리기의 저장 쪽(pdf-lib만 쓰는 순수 부분). 쪽을 그림으로 바꿀 때 원본 쪽 내용(글자·그림·주석)과
// 그 쪽 위젯의 양식 값이 파일에 남지 않게 한다. pdf-lib은 save 때 미참조 객체를 정리하지 않으므로
// 직접 도달 가능성을 따져 지운다. 이 파일은 node 시험(fixtures/pdf-redact.test.mjs)이 그대로 불러 쓴다.
import { PDFArray, PDFDict, PDFName, PDFRef, PDFStream, type PDFDocument, type PDFObject } from 'pdf-lib';

const asDict = (o: PDFObject | undefined): PDFDict | undefined => (o instanceof PDFDict ? o : o instanceof PDFStream ? o.dict : undefined);

/** i번째 쪽(0부터)을 w×h(pt) 크기의 JPEG 한 장짜리 새 쪽으로 바꾼다. 떼어낸 쪽의 참조(쪽 객체 + 주석)를 돌려준다. */
export async function replacePageWithJpeg(doc: PDFDocument, i: number, jpeg: Uint8Array, w: number, h: number): Promise<{ pageRef: PDFRef; widgets: Set<PDFRef> }> {
  const old = doc.getPage(i);
  const widgets = new Set<PDFRef>();
  const annots = old.node.lookupMaybe(PDFName.of('Annots'), PDFArray);
  if (annots) for (let k = 0; k < annots.size(); k++) { const r = annots.get(k); if (r instanceof PDFRef) widgets.add(r); }
  const img = await doc.embedJpg(jpeg);
  const np = doc.insertPage(i, [w, h]);
  np.drawImage(img, { x: 0, y: 0, width: w, height: h });
  doc.removePage(i + 1);
  return { pageRef: old.ref, widgets };
}

// AcroForm 필드 트리에서 떼어낸 쪽의 위젯과, 그 때문에 비게 된 필드를 걷는다.
function pruneFields(doc: PDFDocument, gone: Set<PDFRef>) {
  const acro = asDict(doc.catalog.lookup(PDFName.of('AcroForm')));
  const fields = acro?.lookupMaybe(PDFName.of('Fields'), PDFArray);
  if (!fields) return;
  const prune = (arr: PDFArray, depth: number) => {
    for (let k = arr.size() - 1; k >= 0; k--) {
      const r = arr.get(k);
      if (r instanceof PDFRef && gone.has(r)) { arr.remove(k); continue; }
      const d = r instanceof PDFRef ? asDict(doc.context.lookup(r)) : undefined;
      const kids = d?.lookupMaybe(PDFName.of('Kids'), PDFArray);
      if (kids && depth < 32) {
        prune(kids, depth + 1);
        if (kids.size() === 0) arr.remove(k);
      }
    }
  };
  prune(fields, 0);
}

/** 대상 객체에서 닿는 간접 객체들. blocked(떼어낸 쪽)는 따라가지 않는다. */
function reachable(doc: PDFDocument, blocked: Set<PDFRef>): Set<PDFRef> {
  const seen = new Set<PDFRef>();
  const stack: PDFObject[] = [];
  const t = doc.context.trailerInfo;
  for (const r of [t.Root, t.Info, t.Encrypt]) if (r) stack.push(r);
  if (t.ID) stack.push(t.ID);
  while (stack.length) {
    const o = stack.pop()!;
    if (o instanceof PDFRef) {
      if (seen.has(o) || blocked.has(o)) continue;
      seen.add(o);
      const v = doc.context.lookup(o);
      if (v) stack.push(v);
    } else if (o instanceof PDFArray) {
      for (let k = 0; k < o.size(); k++) stack.push(o.get(k));
    } else if (o instanceof PDFStream) {
      stack.push(o.dict);
    } else if (o instanceof PDFDict) {
      for (const [, v] of o.entries()) stack.push(v);
    }
  }
  return seen;
}

/**
 * 가리기를 마칠 때 한 번: 떼어낸 쪽의 위젯 필드를 걷고, 태그 구조(글자 대체 문구가 번호를 담을 수 있다)를 버리고,
 * 어디서도 닿지 않는 객체(떼어낸 쪽의 콘텐츠 스트림·글꼴·그림·주석)를 파일에서 지운다. 지운 개수를 돌려준다.
 */
export function purgeRedactedPages(doc: PDFDocument, removed: { pageRef: PDFRef; widgets: Set<PDFRef> }[]): number {
  if (!removed.length) return 0;
  const gone = new Set<PDFRef>();
  const blocked = new Set<PDFRef>();
  for (const r of removed) { blocked.add(r.pageRef); for (const w of r.widgets) { gone.add(w); blocked.add(w); } }
  pruneFields(doc, gone);
  doc.catalog.delete(PDFName.of('StructTreeRoot'));
  doc.catalog.delete(PDFName.of('MarkInfo'));
  const keep = reachable(doc, blocked);
  let n = 0;
  for (const [ref] of doc.context.enumerateIndirectObjects()) {
    if (!keep.has(ref)) { doc.context.delete(ref); n++; }
  }
  return n;
}
