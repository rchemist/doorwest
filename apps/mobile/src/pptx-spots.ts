// PPTX 고치기: 엔진(`PptxDeck.spots_geom`, crates/dw-pptx/src/spotgeom.rs)이 준 자리 목록에서 점 아래의 자리를 고른다.
// 자리 하나는 글상자·도형·그룹 자식의 문단 하나, 또는 표 칸 하나다. 목록은 그려지는 차례라 위에 그려진 것부터(뒤에서부터) 본다.
// 같은 글상자의 문단들은 같은 틀(m, lw, lh)을 나눠 쓰므로, 틀 안의 점이면 점에 가장 가까운 문단 띠를 고른다.
import type { OfficeSpot } from './office-types';

export type SpotGeom = {
  id: string;
  kind: 'shape' | 'group' | 'cell';
  shapeId: number;
  name: string;
  text: string;
  locked: boolean;
  hint: string | null;
  multi: boolean;
  /** 줄 공간(글상자 왼쪽 위가 원점) → 슬라이드 격자. */
  m: number[];
  lw: number;
  lh: number;
  /** 줄 공간의 띠 `[x1, x2, y1, y2]`. */
  b: [number, number, number, number];
};

/** 슬라이드 점 → 줄 공간. 뒤집을 수 없는 격자면 null. */
function invert(m: number[], x: number, y: number): [number, number] | null {
  const det = m[0] * m[3] - m[1] * m[2];
  if (!det) return null;
  const dx = x - m[4], dy = y - m[5];
  return [(m[3] * dx - m[2] * dy) / det, (-m[1] * dx + m[0] * dy) / det];
}

/** 줄 공간 사각형 → 슬라이드 사각형(회전이면 감싸는 사각형). */
export function toSlide(m: number[], [x1, x2, y1, y2]: [number, number, number, number]): { x: number; y: number; w: number; h: number } {
  const pts = [[x1, y1], [x2, y1], [x1, y2], [x2, y2]].map(([x, y]) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]);
  const xs = pts.map((p) => p[0]), ys = pts.map((p) => p[1]);
  const minX = Math.min(...xs), minY = Math.min(...ys);
  return { x: minX, y: minY, w: Math.max(...xs) - minX, h: Math.max(...ys) - minY };
}

const same = (a: SpotGeom, b: SpotGeom): boolean => a.kind !== 'cell' && b.kind !== 'cell' && a.shapeId === b.shapeId && a.m.every((v, i) => v === b.m[i]);

/** `(x, y)`(슬라이드 px)에 있는 고칠 수 있는 자리. 없으면 null. */
export function hitSpot(spots: SpotGeom[], x: number, y: number): OfficeSpot | null {
  let end = spots.length;
  while (end > 0) {
    // 틀을 나눠 쓰는 문단들을 한 묶음으로.
    let start = end - 1;
    while (start > 0 && same(spots[start - 1], spots[end - 1])) start--;
    const group = spots.slice(start, end);
    end = start;
    const f = group[0];
    const q = invert(f.m, x, y);
    if (!q || q[0] < 0 || q[1] < 0 || q[0] > f.lw || q[1] > f.lh) continue;
    let best: SpotGeom | null = null;
    let dist = Infinity;
    for (const s of group) {
      const d = q[1] < s.b[2] ? s.b[2] - q[1] : q[1] > s.b[3] ? q[1] - s.b[3] : 0;
      if (d < dist) { dist = d; best = s; }
    }
    if (!best || best.locked) continue;
    return { id: best.id, text: best.text, rect: toSlide(best.m, best.b), hint: best.hint, multiline: best.multi };
  }
  return null;
}
