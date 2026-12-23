// PPTX 찾기·자리 고르기(src/pptx-find.ts, src/pptx-spots.ts)와 차트 그리기(src/pptx-chart-draw.ts) 시험.
// 엔진이 준 JSON 모양(crates/dw-pptx/src/spotgeom.rs)을 손으로 만든 합성 입력만 쓴다. 사용: cd apps/mobile && node --test fixtures/pptx-find.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';

const { findRects } = await import(new URL('../src/pptx-find.ts', import.meta.url).href);
const { hitSpot } = await import(new URL('../src/pptx-spots.ts', import.meta.url).href);
const { drawChartLayout, pickChart } = await import(new URL('../src/pptx-chart-draw.ts', import.meta.url).href);

const FONT = '400 20px "Noto Sans KR"';
// 글자 하나 10px(자간 없음)
const width = (_f, t) => [...t].length * 10;
/** 낱말 하나씩 run으로 쪼갠 줄: `[글, x, 너비, 자간, 밑줄, 올라감, 내려감, 글꼴]` */
const run = (text, x) => [text, x, text.length * 10, 0, 30, 24, 5, FONT];
const IDENT = [1, 0, 0, 1, 0, 0];

test('찾기: 낱말 하나를 가로질러 run을 이어 찾고 사각형은 슬라이드 좌표다', () => {
  const lines = [{ m: [1, 0, 0, 1, 100, 50], r: [run('접수', 0), run(' ', 20), run('번호', 30)] }];
  const hits = findRects(lines, '수 번', width);
  assert.equal(hits.length, 1);
  // "수"는 x 10..20, "번"은 x 30..40 → 10..40, 위 30-24=6, 아래 30+5=35, 이동 (100, 50)
  assert.deepEqual(hits[0], { x: 110, y: 56, w: 30, h: 29 });
});

test('찾기: 대소문자를 가리지 않고, 벌어진 run 사이는 띄어쓰기로 본다', () => {
  const lines = [{ m: IDENT, r: [run('Hello', 0), run('World', 80)] }];
  assert.equal(findRects(lines, 'hello world', width).length, 1);
  assert.equal(findRects(lines, 'helloworld', width).length, 0);
  assert.equal(findRects([{ m: IDENT, r: [run('Hello', 0), run('World', 50)] }], 'helloworld', width).length, 1);
});

test('찾기: 같은 줄에서 여러 번, 회전은 감싸는 사각형', () => {
  const lines = [{ m: IDENT, r: [run('가나가나', 0)] }];
  assert.equal(findRects(lines, '가나', width).length, 2);
  // 90도 돌림: (x, y) → (-y, x)
  const turned = findRects([{ m: [0, 1, -1, 0, 0, 0], r: [run('가나', 0)] }], '가', width)[0];
  assert.equal(turned.w, 29);
  assert.equal(turned.h, 10);
});

test('찾기: 빈 낱말은 아무것도 찾지 않는다', () => {
  assert.deepEqual(findRects([{ m: IDENT, r: [run('가', 0)] }], '', width), []);
});

/** 글상자 하나의 문단 `n`개: 틀 300×120, 문단 띠는 40px씩 */
const para = (i, o = {}) => ({
  id: `s#2/p${i}`, kind: 'shape', shapeId: 2, name: 's', text: `문단${i}`, locked: false, hint: null, multi: false,
  m: [1, 0, 0, 1, 100, 100], lw: 300, lh: 120, b: [7, 293, 40 * i, 40 * i + 40], ...o,
});

test('자리: 점이 든 글상자에서 가장 가까운 문단 띠, 사각형은 슬라이드 좌표', () => {
  const spots = [para(0), para(1), para(2)];
  const hit = hitSpot(spots, 150, 100 + 50);
  assert.equal(hit.id, 's#2/p1');
  assert.deepEqual(hit.rect, { x: 107, y: 140, w: 286, h: 40 });
  assert.equal(hit.multiline, false);
  // 띠 사이 빈틈은 가까운 쪽
  assert.equal(hitSpot([para(0, { b: [7, 293, 0, 20] }), para(1, { b: [7, 293, 80, 100] })], 150, 100 + 70).id, 's#2/p1');
  assert.equal(hitSpot(spots, 50, 50), null, '틀 밖');
});

test('자리: 위에 그려진 것이 먼저, 잠긴 문단이면 아래 것으로 넘어간다', () => {
  const under = { ...para(0), id: 'under', shapeId: 7, lw: 400, lh: 400, b: [0, 400, 0, 400], m: [1, 0, 0, 1, 0, 0] };
  const over = para(0, { id: 'over' });
  assert.equal(hitSpot([under, over], 150, 110).id, 'over');
  assert.equal(hitSpot([under, { ...over, locked: true }], 150, 110).id, 'under');
});

test('자리: 표 칸은 칸마다 틀이 다르고 여러 줄이다, 돌린 틀도 맞는다', () => {
  const cell = (c, x) => ({ id: `s#4/c0,${c}`, kind: 'cell', shapeId: 4, name: 't', text: `칸${c}`, locked: false, hint: c ? '칸0' : null, multi: true, m: [1, 0, 0, 1, x, 100], lw: 100, lh: 50, b: [0, 100, 0, 50] });
  const spots = [cell(0, 100), cell(1, 200)];
  const a = hitSpot(spots, 230, 120);
  assert.equal(a.id, 's#4/c0,1');
  assert.equal(a.hint, '칸0');
  assert.equal(a.multiline, true);
  // 90도 돌린 틀: 줄 공간 (x, y) → (200 - y, 100 + x)
  const turned = [{ ...cell(0, 0), m: [0, 1, -1, 0, 200, 100] }];
  assert.ok(hitSpot(turned, 170, 150));
  assert.equal(hitSpot(turned, 230, 150), null);
});

/** 호출을 남기는 가짜 캔버스 */
function fakeCtx() {
  const calls = [];
  const ctx = {
    calls, fillStyle: '', strokeStyle: '', lineWidth: 1, font: '', textAlign: '', textBaseline: '',
    save: () => calls.push(['save']), restore: () => calls.push(['restore']),
    fillRect: (...v) => calls.push(['fillRect', ...v, ctx.fillStyle]), strokeRect: (...v) => calls.push(['strokeRect', ...v, ctx.strokeStyle, ctx.lineWidth]),
    fill: (p) => calls.push(['fill', p.d, ctx.fillStyle]), stroke: (p) => calls.push(['stroke', p.d, ctx.strokeStyle]),
    translate: (...v) => calls.push(['translate', ...v]), rotate: (a) => calls.push(['rotate', a]),
    fillText: (t, x, y) => calls.push(['fillText', t, x, y, ctx.font, ctx.fillStyle, ctx.textAlign]),
    setLineDash: (d) => calls.push(['dash', d]),
  };
  return ctx;
}
globalThis.Path2D = class { constructor(d) { this.d = d; } };

test('차트: 사각형·경로·글자를 차례로 그리고 skip은 알린다', () => {
  const ctx = fakeCtx();
  const skips = [];
  drawChartLayout(ctx, {
    w: 400, h: 300, plot: null,
    items: [
      { t: 'rect', x: 1, y: 2, w: 3, h: 4, fill: [255, 0, 0, 1], stroke: { color: [0, 0, 0, 1], width: 2, dash: [], round: false } },
      { t: 'path', d: 'M0 0L5 5Z', fill: [0, 255, 0, 0.5], stroke: null },
      { t: 'text', x: 10, y: 20, text: '가', font: FONT, size: 20, color: [1, 2, 3, 1], align: 'center', rot: -45, width: 20 },
      { t: 'skip', reason: '3D view drawn flat' },
    ],
  }, (r) => skips.push(r));
  const names = ctx.calls.map((c) => c[0]);
  assert.deepEqual(names.slice(0, 2), ['save', 'fillRect']);
  assert.deepEqual(ctx.calls[1], ['fillRect', 1, 2, 3, 4, 'rgba(255,0,0,1)']);
  assert.ok(ctx.calls.some((c) => c[0] === 'strokeRect' && c[6] === 2));
  assert.ok(ctx.calls.some((c) => c[0] === 'fill' && c[1] === 'M0 0L5 5Z' && c[2] === 'rgba(0,255,0,0.5)'));
  assert.ok(ctx.calls.some((c) => c[0] === 'fillText' && c[1] === '가' && c[4] === FONT && c[6] === 'center'));
  assert.ok(ctx.calls.some((c) => c[0] === 'rotate' && Math.abs(c[1] + Math.PI / 4) < 1e-9));
  assert.deepEqual(skips, ['chart:3D view drawn flat']);
  assert.equal(names.at(-1), 'restore');
  assert.equal(names.filter((n) => n === 'save').length, names.filter((n) => n === 'restore').length);
});

test('차트: 도형 번호로 짝짓고 없으면 순서로', () => {
  const list = [{ id: 5, chart: 'a' }, { id: 9, chart: 'b' }];
  assert.equal(pickChart(list, 9, 0).chart, 'b');
  assert.equal(pickChart(list, 77, 1).chart, 'b');
  assert.equal(pickChart([], 1, 0), undefined);
});
