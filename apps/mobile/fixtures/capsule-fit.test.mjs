// 캡슐 맞춤(fitCapsule) 시험: 좁은 폰에서 덜 중요한 단추부터 더보기로 옮긴다.
// 사용: cd apps/mobile && node --test fixtures/capsule-fit.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const { fitCapsule } = await import(join(dirname(fileURLToPath(import.meta.url)), '..', 'src', 'capsule-fit.ts'));

const items = (widths) => [
  { id: 'btn-edit', width: widths[0], rank: 0 },
  { id: 'btn-share', width: widths[1], rank: 1 },
  { id: 'btn-more', width: widths[2], rank: 99, pinned: true },
];

test('다 들어가면 모두 보이고 넘침이 없다', () => {
  const r = fitCapsule(items([90, 90, 100]), 400);
  assert.deepEqual(r.visible, ['btn-edit', 'btn-share', 'btn-more']);
  assert.deepEqual(r.overflow, []);
});

test('좁아지면 공유가 먼저 더보기로 간다(고치기 > 공유)', () => {
  const r = fitCapsule(items([90, 90, 100]), 280);
  // 쓸 수 있는 폭 268: 더보기(100) + 고치기(2+90) = 192, 공유까지는 284 > 268
  assert.deepEqual(r.visible, ['btn-edit', 'btn-more']);
  assert.deepEqual(r.overflow, ['btn-share']);
});

test('아주 좁으면 고치기도 더보기로 가고 더보기는 남는다', () => {
  const r = fitCapsule(items([90, 90, 100]), 140);
  assert.deepEqual(r.visible, ['btn-more']);
  assert.deepEqual(r.overflow, ['btn-edit', 'btn-share']);
});

test('보이는 순서는 DOM 순서를 지킨다', () => {
  const r = fitCapsule(items([90, 90, 100]), 400);
  assert.deepEqual(r.visible, ['btn-edit', 'btn-share', 'btn-more']);
});

test('같은 rank가 없어도 덜 중요한 것부터 넘친다', () => {
  const xs = [
    { id: 'a', width: 80, rank: 0 },
    { id: 'b', width: 80, rank: 5 },
    { id: 'c', width: 80, rank: 9 },
    { id: 'more', width: 80, rank: 99, pinned: true },
  ];
  const r = fitCapsule(xs, 200);
  // avail 188: more(80) + a(80+2) = 162, b는 244 > 188
  assert.deepEqual(r.visible, ['a', 'more']);
  assert.deepEqual(r.overflow, ['b', 'c']);
});
