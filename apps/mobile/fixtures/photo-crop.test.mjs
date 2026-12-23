// 사진 자르기 계산(photo-crop.ts) 시험. 그리기·인코딩은 headless E2E가 본다.
// 사용: cd apps/mobile && node --test fixtures/photo-crop.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { cropRect, panCenter, outputSize, fitInside, baseSize, sanitizeRatio, clampZoom } = await import(join(app, 'src/photo-crop.ts'));

test('확대 1배 틀은 원본 안에 들어가는 가장 큰 3:4', () => {
  assert.deepEqual(baseSize(4000, 3000, 3 / 4), { w: 2250, h: 3000 }); // 가로 사진은 높이에 맞춘다
  assert.deepEqual(baseSize(3000, 4000, 3 / 4), { w: 3000, h: 4000 }); // 이미 3:4
  assert.deepEqual(baseSize(1000, 4000, 3 / 4), { w: 1000, h: 1000 / (3 / 4) }); // 길쭉한 사진은 폭에 맞춘다
});

test('잘라낼 사각형: 가운데·확대·경계 보정', () => {
  const r = cropRect(4000, 3000, 3 / 4, 1, 2000, 1500);
  assert.deepEqual(r, { x: 875, y: 0, w: 2250, h: 3000 });
  const z = cropRect(4000, 3000, 3 / 4, 2, 2000, 1500);
  assert.deepEqual(z, { x: 1438, y: 750, w: 1125, h: 1500 });
  // 가운데를 사진 밖으로 끌어도 틀은 원본 안에 머문다
  const edge = cropRect(4000, 3000, 3 / 4, 2, -500, 99999);
  assert.deepEqual(edge, { x: 0, y: 1500, w: 1125, h: 1500 });
  const far = cropRect(4000, 3000, 3 / 4, 1, 99999, 0);
  assert.equal(far.x + far.w, 4000);
});

test('확대 값은 1~4배로 고정, 이상한 값은 1배', () => {
  assert.equal(clampZoom(0.2), 1);
  assert.equal(clampZoom(9), 4);
  assert.equal(clampZoom(NaN), 1);
  const r = cropRect(4000, 3000, 3 / 4, 99, 2000, 1500);
  assert.deepEqual([r.w, r.h], [563, 750]);
});

test('칸 비율이 이상하면 3:4', () => {
  assert.equal(sanitizeRatio(0), 3 / 4);
  assert.equal(sanitizeRatio(NaN), 3 / 4);
  assert.equal(sanitizeRatio(10), 3 / 4);
  assert.equal(sanitizeRatio(null), 3 / 4);
  assert.equal(sanitizeRatio(1), 1);
});

test('끌면 틀 가운데가 반대로 움직인다', () => {
  assert.deepEqual(panCenter(1000, 1000, 10, -20, 5), { cx: 950, cy: 1100 });
});

test('출력 크기: 긴 변 1200px 상한, 작으면 그대로', () => {
  assert.deepEqual(outputSize(2250, 3000), { w: 900, h: 1200 });
  assert.deepEqual(outputSize(3000, 2250), { w: 1200, h: 900 });
  assert.deepEqual(outputSize(600, 800), { w: 600, h: 800 });
  assert.deepEqual(outputSize(1200, 1200), { w: 1200, h: 1200 });
  assert.deepEqual(outputSize(1, 5000), { w: 1, h: 1200 });
});

test('칸 안쪽에 꽉 맞추기(contain)', () => {
  assert.deepEqual(fitInside(300, 400, 3 / 4), { w: 300, h: 400 });
  const wide = fitInside(500, 400, 3 / 4); // 칸이 넓으면 높이에 맞춘다
  assert.equal(wide.h, 400); assert.equal(wide.w, 300);
  const tall = fitInside(300, 900, 3 / 4); // 칸이 길면 폭에 맞춘다
  assert.equal(tall.w, 300); assert.equal(tall.h, 400);
});
