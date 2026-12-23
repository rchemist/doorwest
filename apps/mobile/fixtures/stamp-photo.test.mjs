// 사진에서 도장 가져오기(stamp-photo.ts) 시험: 합성 사진(누런 종이·그늘·잡티·붉은 원 도장).
// 사용: cd apps/mobile && node --test fixtures/stamp-photo.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { extractRedInk, INK_RGB } = await import(join(app, 'src/stamp-photo.ts'));

// 결정적 의사 난수
let seed = 7;
const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32);

function photo(w, h, { cx, cy, rOut, rIn, ink = [190, 50, 52], speck = false }) {
  const px = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4;
      const shade = 1 - 0.28 * (x / w); // 오른쪽으로 갈수록 그늘
      const n = (rnd() - 0.5) * 14;
      px[i] = 238 * shade + n; px[i + 1] = 231 * shade + n; px[i + 2] = 214 * shade + n; px[i + 3] = 255; // 누런 종이
      const d = Math.hypot(x - cx, y - cy);
      if (d <= rOut && d >= rIn) { px[i] = ink[0] + n; px[i + 1] = ink[1] + n; px[i + 2] = ink[2] + n; }
    }
  }
  if (speck) for (const [sx, sy] of [[3, 3], [w - 4, h - 4]]) { const i = (sy * w + sx) * 4; px[i] = 200; px[i + 1] = 90; px[i + 2] = 90; }
  return px;
}

test('종이 배경은 투명, 붉은 고리는 남는다', () => {
  const w = 400, h = 300;
  const r = extractRedInk(photo(w, h, { cx: 200, cy: 150, rOut: 90, rIn: 80 }), w, h);
  assert.ok(r);
  let bgOpaque = 0, solid = 0;
  for (let i = 0; i < r.w * r.h; i++) {
    const a = r.rgba[i * 4 + 3];
    if (a > 8) {
      assert.deepEqual([r.rgba[i * 4], r.rgba[i * 4 + 1], r.rgba[i * 4 + 2]], [...INK_RGB]);
    }
    if (a === 255) solid++;
  }
  // 모서리(종이)는 완전 투명
  for (const [x, y] of [[0, 0], [r.w - 1, 0], [0, r.h - 1], [r.w - 1, r.h - 1]]) bgOpaque += r.rgba[(y * r.w + x) * 4 + 3];
  assert.equal(bgOpaque, 0);
  assert.ok(solid > 3000, `ink px ${solid}`);
  // 안쪽(고리 안 종이)도 투명
  assert.equal(r.rgba[((r.h >> 1) * r.w + (r.w >> 1)) * 4 + 3], 0);
});

test('잉크 둘레로 잘린다(고리 지름 + 여백)', () => {
  const w = 400, h = 300;
  const r = extractRedInk(photo(w, h, { cx: 150, cy: 120, rOut: 60, rIn: 50 }), w, h);
  assert.ok(r.w >= 120 && r.w <= 140 && r.h >= 120 && r.h <= 140, `${r.w}x${r.h}`);
});

test('붉은 잉크가 없으면 null(회색 그늘만)', () => {
  const w = 100, h = 100;
  const px = new Uint8ClampedArray(w * h * 4);
  for (let i = 0; i < w * h; i++) { px[i * 4] = px[i * 4 + 1] = px[i * 4 + 2] = 90 + (i % 40); px[i * 4 + 3] = 255; }
  assert.equal(extractRedInk(px, w, h), null);
});

test('연한 도장 잉크도 찾는다', () => {
  const w = 300, h = 300;
  const r = extractRedInk(photo(w, h, { cx: 150, cy: 150, rOut: 70, rIn: 55, ink: [215, 120, 118] }), w, h);
  assert.ok(r && r.inkPx > 1000, `${r?.inkPx}`);
});
