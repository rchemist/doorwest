// text-scale.ts의 순수 계산(견본 px·네이티브 배수 → 1~2배) 시험. 기기 읽기는 기기 확인(IT)에서 본다.
import test from 'node:test';
import assert from 'node:assert/strict';
import { clampScale } from '../src/text-scale.ts';

test('iOS 견본: 기준 17px는 1배', () => {
  assert.equal(clampScale(17), 1);
});

test('iOS 견본: 큰 글자 단계는 비율로, 2배에서 막춤', () => {
  assert.ok(Math.abs(clampScale(20) - 20 / 17) < 1e-9);
  assert.ok(Math.abs(clampScale(23) - 23 / 17) < 1e-9);
  assert.equal(clampScale(34), 2);
  assert.equal(clampScale(68), 2);
});

test('견본을 못 읽으면 1배', () => {
  assert.equal(clampScale(null), 1);
  assert.equal(clampScale(undefined), 1);
  assert.equal(clampScale(0), 1);
  assert.equal(clampScale(Number.NaN), 1);
});

test('Android 다리 배수는 견본보다 이기고 1~2배로 막춰진다', () => {
  assert.equal(clampScale(16, 1.3), 1.3);
  assert.equal(clampScale(17, 0.85), 1); // 1배 아래로는 안 내려간다
  assert.equal(clampScale(null, 2.4), 2);
  assert.equal(clampScale(null, 0), 1); // 없는 답은 없는 것과 같다
});

test('없는 것 투성이면 1배', () => {
  assert.equal(clampScale(), 1);
});
