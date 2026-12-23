// PDF 고치기: 서명·도장·사진을 누른 자리에 놓을 때 글자 줄(날짜·성명 따위) 위에 얹히지 않게 빈 곳으로 민다.
// 화면 요소를 쓰지 않는 순수 계산이라 node 테스트(fixtures/pdf-free-spot.test.mjs)로 지킨다.
// 좌표는 쪽 좌표(pt, 배율 1, 왼쪽 위 원점)이며 want와 blocks·page의 단위가 같기만 하면 된다.
export type Rect = { x: number; y: number; w: number; h: number };

/** 자리를 옮기는 한계(pt). 이보다 먼 빈 곳은 "누른 자리 근처"가 아니니 아래로 더 내려간다. */
const MAX_NEAR = 150;
const PAD = 4; // 글자와 그림 사이 여백
const DIRS = ['down', 'right', 'up', 'left'] as const;
type Dir = (typeof DIRS)[number];

function hit(a: Rect, b: Rect, pad: number): boolean {
  return a.x < b.x + b.w + pad && a.x + a.w + pad > b.x && a.y < b.y + b.h + pad && a.y + a.h + pad > b.y;
}

function inside(r: Rect, page: { w: number; h: number }): boolean {
  return r.x >= -0.01 && r.y >= -0.01 && r.x + r.w <= page.w + 0.01 && r.y + r.h <= page.h + 0.01;
}

/** 방향 하나로 겹치는 것이 없어질 때까지 민다. 그 방향으로 쪽 밖에 나가면 null. */
function push(want: Rect, blocks: Rect[], page: { w: number; h: number }, dir: Dir): Rect | null {
  const r = { ...want };
  for (let n = 0; n < 64; n++) {
    const over = blocks.filter((b) => hit(r, b, PAD));
    if (!over.length) return inside(r, page) ? r : null; // 민 자리가 쪽 밖이면 실패
    if (dir === 'down') r.y = Math.max(...over.map((b) => b.y + b.h)) + PAD;
    else if (dir === 'up') r.y = Math.min(...over.map((b) => b.y)) - PAD - r.h;
    else if (dir === 'right') r.x = Math.max(...over.map((b) => b.x + b.w)) + PAD;
    else r.x = Math.min(...over.map((b) => b.x)) - PAD - r.w;
    if (!inside(r, page)) return null;
  }
  return null;
}

/**
 * want 자리가 blocks와 겹치지 않으면 그대로 돌려준다. 겹치면 아래 → 오른쪽 → 위 → 왼쪽으로 밀어 본 뒤
 * 옮긴 거리가 가장 짧은 자리를 고른다(같은 거리면 이 순서). 누른 자리 근처(MAX_NEAR)에 없으면 쪽의
 * 마지막 글자 줄 아래 빈 곳에 놓고, 그것도 쪽 밖이면 누른 자리를 쪽 안으로만 잘라 돌려준다.
 * moved는 자리를 옮겼는지이다(알림 문구에 쓴다).
 */
export function freeSpot(want: Rect, blocks: Rect[], page: { w: number; h: number }): { rect: Rect; moved: boolean } {
  const keep = { ...want }; // 쪽 밖으로 나가지 않게
  keep.x = Math.min(Math.max(0, want.x), Math.max(0, page.w - want.w));
  keep.y = Math.min(Math.max(0, want.y), Math.max(0, page.h - want.h));
  const clamped = keep.x !== want.x || keep.y !== want.y;
  if (!blocks.some((b) => hit(keep, b, PAD))) return { rect: keep, moved: clamped };
  let best: Rect | null = null;
  let bestD = Infinity;
  for (const dir of DIRS) {
    const r = push(keep, blocks, page, dir);
    if (!r) continue;
    const d = Math.hypot(r.x - keep.x, r.y - keep.y);
    if (d > MAX_NEAR || d >= bestD) continue;
    best = r;
    bestD = d;
  }
  if (best) return { rect: best, moved: true };
  const bottom = Math.max(...blocks.map((b) => b.y + b.h)) + PAD;
  const below = push({ x: keep.x, y: bottom, w: keep.w, h: keep.h }, blocks, page, 'down');
  return below ? { rect: below, moved: true } : { rect: keep, moved: clamped };
}
