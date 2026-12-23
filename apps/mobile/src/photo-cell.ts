// 사진 칸: HWP 표 칸의 안쪽 크기를 재고, "사진" 라벨 칸을 찾는다. 엔진 호출만 있고 화면은 모른다.
// 크기 확인은 /tmp Node 프로브로 했다: getCellPropertiesByPath의 height는 칸에 저장된 값이라 다른 칸이 줄 높이를
// 키우면 실제보다 작다. 그래서 첫 쪽 배치(getPageControlLayout, px)의 칸 사각형을 우선 쓴다.
import type { HwpDocument } from '@rhwp/core';
import type { SignHit } from './sign';
import type { Spot } from './sign-spots-text';
import { sanitizeRatio } from './photo-crop';

const HU_PER_PX = 75; // 7200HU/in ÷ 96px/in
const MIN_INNER_HU = 2835; // 칸 안쪽이 10mm보다 좁으면 칸 그림으로 넣지 않는다(띄워 놓기로)

export type CellInner = { wHu: number; hHu: number };
export type PhotoCell = Spot & { ratio: number };

type LayoutCell = { x: number; y: number; w: number; h: number; cellIdx: number };
// 쪽 배치에서 (문단, 컨트롤)의 표를 찾아 칸 사각형(px)을 얻는다.
function layoutCell(doc: HwpDocument, page: number, sec: number, para: number, ctrl: number, cellIdx: number): LayoutCell | null {
  try {
    const L = JSON.parse(doc.getPageControlLayout(page));
    const t = (L.controls ?? []).find((k: any) => k.type === 'table' && k.secIdx === sec && k.paraIdx === para && k.controlIdx === ctrl);
    return (t?.cells ?? []).find((c: LayoutCell) => c.cellIdx === cellIdx) ?? null;
  } catch { return null; }
}

/** 누른 칸의 안쪽 크기(HWPUNIT, 여백 뺀 것). 칸이 아니거나 너무 좁으면 null. */
export function cellInner(doc: HwpDocument, page: number, hit: SignHit): CellInner | null {
  const path = hit.cellPath;
  if (!path || !path.length) return null;
  const parent = hit.parentParaIndex ?? hit.paragraphIndex;
  const last = path[path.length - 1];
  let p: any;
  try { p = JSON.parse(doc.getCellPropertiesByPath(hit.sectionIndex, parent, JSON.stringify(path), last.cellIndex)); } catch { return null; }
  let w = Number(p.width), h = Number(p.height);
  if (path.length === 1) {
    const c = layoutCell(doc, page, hit.sectionIndex, parent, path[0].controlIndex, path[0].cellIndex);
    if (c) { w = c.w * HU_PER_PX; h = c.h * HU_PER_PX; }
  }
  const wHu = w - (Number(p.paddingLeft) || 0) - (Number(p.paddingRight) || 0);
  const hHu = h - (Number(p.paddingTop) || 0) - (Number(p.paddingBottom) || 0);
  if (!(wHu >= MIN_INNER_HU && hHu >= MIN_INNER_HU)) return null;
  return { wHu: Math.floor(wHu), hHu: Math.floor(hHu) };
}

type Hit = { sec: number; para: number; charOffset: number; length: number; cellContext?: { parentPara: number; ctrlIdx: number; cellIdx: number; cellPara: number } };
const LABEL_MAX_CHARS = 10; // "사진"·"사 진"·"사진(3x4)"처럼 짧은 칸만 사진 칸으로 본다

/** "사진" 글자만 든 짧은 표 칸들. 칸 전체가 눌림 자리이고, ratio는 칸 안쪽의 폭÷높이. */
export function findPhotoCells(doc: HwpDocument): PhotoCell[] {
  const out: PhotoCell[] = [];
  let found: Hit[] = [];
  try { found = JSON.parse(doc.searchAllText('사진', false, true)); } catch { return out; }
  for (const h of Array.isArray(found) ? found : []) {
    const cc = h.cellContext;
    if (!cc) continue;
    try {
      if (doc.getCellParagraphLength(h.sec, cc.parentPara, cc.ctrlIdx, cc.cellIdx, cc.cellPara) > LABEL_MAX_CHARS) continue;
      const rs = JSON.parse(doc.getSelectionRectsInCell(h.sec, cc.parentPara, cc.ctrlIdx, cc.cellIdx, cc.cellPara, h.charOffset, cc.cellPara, h.charOffset + h.length));
      if (!Array.isArray(rs) || !rs.length) continue;
      const page: number = rs[0].pageIndex;
      const c = layoutCell(doc, page, h.sec, cc.parentPara, cc.ctrlIdx, cc.cellIdx);
      if (!c) continue;
      if (out.some((s) => s.page === page && Math.abs(s.x - c.x) < 1 && Math.abs(s.y - c.y) < 1)) continue;
      const hit: SignHit = { sectionIndex: h.sec, paragraphIndex: cc.parentPara, charOffset: 0, parentParaIndex: cc.parentPara, cellPath: [{ controlIndex: cc.ctrlIdx, cellIndex: cc.cellIdx, cellParaIndex: cc.cellPara }] };
      const inner = cellInner(doc, page, hit);
      if (!inner) continue;
      out.push({ page, x: c.x, y: c.y, w: c.w, h: c.h, cx: c.x + c.w / 2, cy: c.y + c.h / 2, ratio: sanitizeRatio(inner.wHu / inner.hHu) });
    } catch { /* 이 칸은 건너뛴다 */ }
  }
  return out.sort((a, b) => a.page - b.page || a.y - b.y || a.x - b.x);
}
