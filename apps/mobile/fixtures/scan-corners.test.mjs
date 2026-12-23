// 모서리 고치기 기하 도우미(scan-corners.ts) 시험: 기본 사각형·볼록 판정(오목·찌그러짐 거부)·꼭짓점 옮기기·안 잘림.
// 사용: cd apps/mobile && node --test fixtures/scan-corners.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { insetQuad, isConvexQuad, movedQuad, canPlaceQuad } = await import(join(app, 'src/scan-corners.ts'));

// [x0,y0, x1,y1, x2,y2, x3,y3](왼위→오위→오아→왼아), 0..1
const square = [0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];

test('insetQuad: 사진 전체에서 안쪽으로 물린 기본 사각형', () => {
  assert.deepEqual(insetQuad(), [0.05, 0.05, 0.95, 0.05, 0.95, 0.95, 0.05, 0.95]);
  assert.deepEqual(insetQuad(0.1), [0.1, 0.1, 0.9, 0.1, 0.9, 0.9, 0.1, 0.9]);
  // 기본 사각형은 스스로 볼록이어야 한다(윤곽을 못 찾았을 때의 출발점)
  assert.equal(isConvexQuad(insetQuad()), true);
});

test('isConvexQuad: 볼록은 참, 오목 잎사귀와 찌그러진 것은 거짓', () => {
  assert.equal(isConvexQuad(square), true);
  // 회전해도(시작 꼭짓점이 달라도) 볼록은 볼록이다
  assert.equal(isConvexQuad([0.9, 0.2, 0.9, 0.8, 0.1, 0.8, 0.1, 0.2]), true);
  // 왼위를 대각선 안쪽으로 접어 넣은 잎사귀(오목)
  assert.equal(isConvexQuad([0.5, 0.55, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8]), false);
  // 왼위가 오른위를 지나쳐 감은 것(꼭짓점 순서가 꼬인 자기교차)
  assert.equal(isConvexQuad([0.95, 0.3, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8]), false);
  // 네 점이 한 줄(면적 0)
  assert.equal(isConvexQuad([0.1, 0.1, 0.9, 0.1, 0.9, 0.1, 0.1, 0.1]), false);
  // 한 점으로 모두 몰린 것(면적 0)
  assert.equal(isConvexQuad([0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5]), false);
  // 꼭짓점 하나가 다른 꼭짓점에 정확히 닿은 삼각형은 볼록이다(판정 규칙은 오목만 거부한다)
  assert.equal(isConvexQuad([0.5, 0.5, 0.9, 0.2, 0.9, 0.8, 0.5, 0.5]), true);
});

test('movedQuad: i번 꼭짓점만 옮기고, 0..1 안으로 잘라 넣는다', () => {
  const moved = movedQuad(square, 0, 0.06, 0.15);
  assert.deepEqual(moved, [0.06, 0.15, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8]);
  // 화면 밖 좌표는 사진 가장자리에 붙는다(손잡이가 사진 밖으로 나가지 않는다)
  assert.deepEqual(movedQuad(square, 2, 1.5, -0.5), [0.1, 0.2, 0.9, 0.2, 1, 0, 0.1, 0.8]);
  // 원래 배열은 그대로다(거부했을 때 마지막 볼록 자리를 유지하려고)
  assert.deepEqual(square, [0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8]);
});

test('canPlaceQuad: 볼록을 유지하는 자리만 옮길 수 있다', () => {
  // 바깥으로 벌리는 이동은 옮길 수 있다
  assert.equal(canPlaceQuad(square, 0, 0.06, 0.15), true);
  // 왼위가 오른위를 지나쳐 감으면(오목) 거부한다 — 끌기·화살표가 같은 판정을 쓴다
  assert.equal(canPlaceQuad(square, 0, 0.95, 0.3), false);
  assert.equal(canPlaceQuad(square, 0, 0.5, 0.55), false); // 가운데로 접어 넣은 잎사귀(오목)
  // 같은 자리는 그대로 볼록이므로 옮길 수 있다
  assert.equal(canPlaceQuad(square, 3, 0.1, 0.8), true);
});
