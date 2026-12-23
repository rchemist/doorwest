// HWP·HWPX 표 칸에 넣은 글자의 모양 맞추기.
// 빈 칸 문단의 기본 글자 모양은 서식 글자(예: 13pt)보다 작은 경우가 많아, 넣은 글자가 혼자 작게 보인다.
// 넣은 글자에 가까운 글자의 모양을 입힌다: ① 같은 칸의 가장 가까운 글자 → ② 같은 줄의 이름표 칸(왼쪽 우선)
// → ③ 없으면 문단 자기 모양 그대로 둔다. 이미 글자가 있던 문단에 끼운 글자는 엔진이 이웃 모양을 물려주므로 손대지 않는다.
import type { HwpDocument } from '@rhwp/core';

export type CellStep = { controlIndex: number; cellIndex: number; cellParaIndex: number };
type Run = { startOffset: number; endOffset: number; charShapeId: number };

const J = JSON.stringify;

/** 넣기 전에 부른다: 이 칸 문단이 비어 있었는지 */
export function cellParaEmpty(doc: HwpDocument, sec: number, parent: number, path: CellStep[]): boolean {
  try { return doc.getCellParagraphLengthByPath(sec, parent, J(path)) === 0; } catch { return false; }
}

// 칸 문단에서 at 자리 글자의 모양(at < 0이면 마지막 글자).
function shapeIn(doc: HwpDocument, sec: number, parent: number, path: CellStep[], at: number): number | null {
  const p = J(path);
  const len = doc.getCellParagraphLengthByPath(sec, parent, p);
  if (len <= 0) return null;
  const i = at < 0 ? len - 1 : Math.min(at, len - 1);
  const runs: Run[] = JSON.parse(doc.getCharShapeRunsInCellByPath(sec, parent, p, i, i + 1));
  return runs[0]?.charShapeId ?? null;
}

const withLast = (path: CellStep[], last: Partial<CellStep>) => [...path.slice(0, -1), { ...path[path.length - 1], ...last }];

// 한 칸 안에서 글자가 있는 문단 중 기준 문단에 가장 가까운 것의 모양(위 문단이면 마지막 글자, 아래면 첫 글자).
function nearestInCell(doc: HwpDocument, sec: number, parent: number, path: CellStep[], from: number | null): number | null {
  const count = doc.getCellParagraphCountByPath(sec, parent, J(path));
  const order: { i: number; tail: boolean }[] = [];
  if (from == null) for (let i = 0; i < count; i++) order.push({ i, tail: false });
  else for (let d = 1; d < count; d++) {
    if (from - d >= 0) order.push({ i: from - d, tail: true });
    if (from + d < count) order.push({ i: from + d, tail: false });
  }
  for (const { i, tail } of order) {
    const id = shapeIn(doc, sec, parent, withLast(path, { cellParaIndex: i }), tail ? -1 : 0);
    if (id != null) return id;
  }
  return null;
}

// 같은 줄의 다른 칸(가까운 왼쪽 칸 먼저, 다음 오른쪽 칸)에서 글자 모양을 찾는다.
function nearestInRow(doc: HwpDocument, sec: number, parent: number, path: CellStep[]): number | null {
  const tablePath = J([...path.slice(0, -1), { controlIndex: path[path.length - 1].controlIndex }]);
  const { cellCount } = JSON.parse(doc.getTableDimensionsByPath(sec, parent, tablePath)) as { cellCount: number };
  const me = JSON.parse(doc.getCellInfoByPath(sec, parent, J(path))) as { row: number; col: number };
  const same: { cell: number; col: number }[] = [];
  for (let c = 0; c < cellCount; c++) {
    if (c === path[path.length - 1].cellIndex) continue;
    const info = JSON.parse(doc.getCellInfoByPath(sec, parent, J(withLast(path, { cellIndex: c, cellParaIndex: 0 })))) as { row: number; col: number; rowSpan: number };
    if (me.row >= info.row && me.row < info.row + Math.max(1, info.rowSpan)) same.push({ cell: c, col: info.col });
  }
  // 왼쪽 칸은 가까운 순, 그다음 오른쪽 칸 가까운 순.
  same.sort((a, b) => {
    const ka = a.col < me.col ? me.col - a.col : 1000 + a.col - me.col;
    const kb = b.col < me.col ? me.col - b.col : 1000 + b.col - me.col;
    return ka - kb;
  });
  for (const s of same) {
    const id = nearestInCell(doc, sec, parent, withLast(path, { cellIndex: s.cell, cellParaIndex: 0 }), null);
    if (id != null) return id;
  }
  return null;
}

/** 넣은 직후에 부른다. wasEmpty는 cellParaEmpty()의 답. 모양을 바꿨으면 true. */
export function matchCellTextShape(doc: HwpDocument, sec: number, parent: number, path: CellStep[], start: number, len: number, wasEmpty: boolean): boolean {
  if (!wasEmpty || len <= 0 || !path.length) return false;
  try {
    const here = path[path.length - 1].cellParaIndex;
    const id = nearestInCell(doc, sec, parent, path, here) ?? nearestInRow(doc, sec, parent, path);
    if (id == null) return false;
    const now = shapeIn(doc, sec, parent, path, start);
    if (now === id) return false;
    const res = JSON.parse(doc.setCharShapeIdInCellByPath(sec, parent, J(path), start, start + len, id));
    console.log(`S0 cell shape ${now} -> ${id} ok=${res.ok !== false}`);
    return res.ok !== false;
  } catch (e) {
    console.error('S0 cell shape match failed', e); // 모양을 못 맞춰도 넣은 글자는 그대로 둔다
    return false;
  }
}
