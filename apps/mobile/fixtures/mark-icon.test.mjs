// 표시 도구 막대 아이콘(mark.ts). 고른 표시 모양·잉크 색을 그대로 보여야 다시 눌러 바꿨을 때 알아본다.
// 사용: cd apps/mobile && node --test fixtures/mark-icon.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const mark = await import(join(app, 'src/mark.ts'));

test('표시 모양마다 다른 아이콘을 돌려준다', () => {
  const icons = ['check', 'circle', 'cross', 'date'].map((k) => mark.markIcon(k));
  assert.ok(icons.every((s) => /^<svg[\s\S]*<\/svg>$/.test(s)), 'svg 조각');
  assert.equal(new Set(icons).size, 4, '모양마다 그림이 다르다');
  assert.match(mark.markIcon('date'), /<rect[^>]*rx="3"/, '날짜는 달력');
});

test('잉크 색은 #rrggbb이다', () => {
  assert.match(mark.markInkHex(), /^#[0-9a-f]{6}$/);
});
