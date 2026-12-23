// PPTX 글자 폭 측정기(src/pptx-measure.ts) 시험: 가짜 캔버스로 호출 횟수·캐시·묶음 규칙을 확인한다.
// 합성 입력만 쓴다. 사용: cd apps/mobile && node --test fixtures/pptx-measure.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';

const { createMeasurer } = await import(new URL('../src/pptx-measure.ts', import.meta.url).href);

/** 글자 폭이 정해진 가짜 캔버스: 한글·한자 16px, 그 밖은 8px. measureText 호출을 센다. */
function fakeCtx() {
  const ctx = {
    font: '', calls: [], letterSpacing: '4px',
    measureText(s) {
      ctx.calls.push([ctx.font, s]);
      let w = 0;
      for (const ch of s) w += /[\uac00-\ud7af\u4e00-\u9fff]/.test(ch) ? 16 : 8;
      return { width: w, fontBoundingBoxAscent: 15, fontBoundingBoxDescent: 4 };
    },
  };
  return ctx;
}

const CSS = '400 16px "Noto Sans KR", sans-serif';

test('측정기: 조각마다 폭을 같은 순서로 돌려준다', () => {
  const m = createMeasurer(fakeCtx());
  const w = m.widths(CSS, ['가나다', 'abc', '', '가a'].join('\u0000'));
  assert.deepEqual([...w], [48, 24, 0, 24]);
});

test('측정기: 한글은 글자 하나 폭을 캐시해 더한다(같은 글자는 한 번만 잰다)', () => {
  const ctx = fakeCtx();
  const m = createMeasurer(ctx);
  m.widths(CSS, ['가나다', '다나가', '가가가가'].join('\u0000'));
  const singles = ctx.calls.filter(([, s]) => s.length === 1).map(([, s]) => s);
  assert.deepEqual([...new Set(singles)].sort(), ['가', '나', '다']);
  assert.equal(singles.length, 3); // 가·나·다 각 한 번
});

test('측정기: 같은 조각을 다시 물으면 캔버스를 부르지 않는다', () => {
  const ctx = fakeCtx();
  const m = createMeasurer(ctx);
  m.widths(CSS, 'hello\u0000world');
  const n = ctx.calls.length;
  m.widths(CSS, 'world\u0000hello');
  assert.equal(ctx.calls.length, n);
});

test('측정기: 글꼴마다 따로 캐시하고 reset이 비운다', () => {
  const ctx = fakeCtx();
  const m = createMeasurer(ctx);
  m.widths(CSS, 'abc');
  m.widths('700 16px serif', 'abc');
  assert.equal(ctx.calls.length, 2);
  m.reset();
  m.widths(CSS, 'abc');
  assert.equal(ctx.calls.length, 3);
});

test('측정기: 자간은 캔버스에서 0으로 둔다(Rust가 더한다)', () => {
  const ctx = fakeCtx();
  createMeasurer(ctx).widths(CSS, 'a');
  assert.equal(ctx.letterSpacing, '0px');
});

test('측정기: 글꼴 상자 높이를 [ascent, descent]로 준다', () => {
  const m = createMeasurer(fakeCtx());
  assert.deepEqual([...m.metrics(CSS)], [15, 4]);
});

test('측정기: 상자 정보가 없는 캔버스는 글자 크기 비율로 대신한다', () => {
  const ctx = { font: '', measureText: () => ({ width: 1 }) };
  const [a, d] = createMeasurer(ctx).metrics('400 20px sans-serif');
  assert.ok(Math.abs(a - 18.6) < 0.01 && Math.abs(d - 5) < 0.01);
});

test('측정기: 한 호출에 글꼴 하나, 조각 수만큼만 캔버스를 부른다', () => {
  const ctx = fakeCtx();
  const m = createMeasurer(ctx);
  const pieces = Array.from({ length: 50 }, (_, i) => `word${i}`);
  m.widths(CSS, pieces.join('\u0000'));
  assert.equal(ctx.calls.length, 50);
});
