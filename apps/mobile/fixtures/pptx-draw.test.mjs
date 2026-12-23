// PPTX 그리기 목록 → Canvas 2D(src/pptx-draw.ts) 시험: 가짜 캔버스에 남은 호출을 확인한다.
// 합성 입력만 쓴다. 사용: cd apps/mobile && node --test fixtures/pptx-draw.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';

/** 경로 조각: 무엇이 찼는지 남긴다. */
class FakePath {
  constructor(d = '') {
    this.ops = [];
    // 경로 문자열(`M x y`·`L x y`·`C …`·`Z`)도 읽는다.
    const t = d.match(/[MLCZ]|-?[\d.]+/g) ?? [];
    for (let i = 0; i < t.length; i++) {
      const k = t[i];
      if (k === 'Z') {
        this.ops.push(['Z']);
        continue;
      }
      const n = k === 'C' ? 6 : 2;
      this.ops.push([k, ...t.slice(i + 1, i + 1 + n).map(Number)]);
      i += n;
    }
  }
  moveTo(x, y) { this.ops.push(['M', x, y]); }
  lineTo(x, y) { this.ops.push(['L', x, y]); }
  bezierCurveTo(a, b, c, d, e, f) { this.ops.push(['C', a, b, c, d, e, f]); }
  closePath() { this.ops.push(['Z']); }
  rect(x, y, w, h) { this.ops.push(['R', x, y, w, h]); }
}
class FakeMatrix {
  constructor(v) {
    this.v = v ?? [1, 0, 0, 1, 0, 0];
    [this.a, this.b, this.c, this.d, this.e, this.f] = this.v;
  }
}
globalThis.Path2D = FakePath;
globalThis.DOMMatrix = FakeMatrix;

const { drawPptx } = await import(new URL('../src/pptx-draw.ts', import.meta.url).href);

/** 격자 `base`인 가짜 캔버스. 상태 바꾸는 호출은 `calls`에 차례로 남는다. */
function fakeCtx(base = [1, 0, 0, 1, 0, 0]) {
  const kept = [];
  const ctx = {
    calls: [], lineWidth: 1, strokeStyle: '', fillStyle: '', globalAlpha: 1,
    getTransform() { return Object.assign(new FakeMatrix(base), { v: base }); },
    setTransform: (...v) => { base = v; ctx.calls.push(['x', ...v]); },
    save() { ctx.calls.push(['S']); kept.push({ globalAlpha: ctx.globalAlpha }); },
    restore() { ctx.calls.push(['R']); Object.assign(ctx, kept.pop()); },
    clip(p, rule) { ctx.calls.push(['c', p.ops, rule]); },
    fill(p, rule) { ctx.calls.push(['f', p?.ops ?? p, rule, ctx.fillStyle]); },
    stroke(p) { ctx.calls.push(['s', p.ops, ctx.lineWidth]); },
    strokeRect(...v) { ctx.calls.push(['sr', ...v]); },
    drawImage(...v) { ctx.calls.push(['di', ...v.slice(1)]); },
    fillRect(...v) { ctx.calls.push(['fr', ...v]); },
    translate(...v) { ctx.calls.push(['t', ...v]); },
    scale(...v) { ctx.calls.push(['k', ...v]); },
    setLineDash(v) { ctx.calls.push(['d', ...v]); },
    fillText(t, x, y) { ctx.calls.push(['ft', t, x, y, ctx.font, ctx.fillStyle, ctx.direction, ctx.letterSpacing, ctx.fontKerning, ctx.textAlign, ctx.textBaseline]); },
    strokeText(t, x, y) { ctx.calls.push(['st', t, x, y, ctx.lineWidth, ctx.strokeStyle]); },
    beginPath() { ctx.calls.push(['b']); },
    rect(...v) { ctx.calls.push(['rc', ...v]); },
    createLinearGradient: (...v) => ({ v, stops: [], addColorStop(o, c) { this.stops.push([o, c]); } }),
    createRadialGradient: (...v) => ({ v, stops: [], addColorStop(o, c) { this.stops.push([o, c]); } }),
  };
  return ctx;
}

/** 격자 명령 `["x",m]`을 제외하고, 도형마다 칠한 횟수를 센다. */
const fills = (ctx) => ctx.calls.filter((c) => c[0] === 'f');
const strokes = (ctx) => ctx.calls.filter((c) => c[0] === 's');

test('그리기: 채움은 부르기 전 격자 × 도형 격자로 치고 끝나면 돌려준다', () => {
  const ctx = fakeCtx([2, 0, 0, 1, 10, 20]);
  drawPptx(ctx, { w: 100, h: 100, c: [
    ['x', [3, 0, 0, 4, 1, 2]],
    ['f', 'M0 0 L5 0 L5 5 Z', ['#', '#ff0000', 0.5]],
  ] });
  assert.deepEqual(ctx.calls[0], ['x', 6, 0, 0, 4, 12, 22]);
  assert.deepEqual(fills(ctx), [['f', [['M', 0, 0], ['L', 5, 0], ['L', 5, 5], ['Z']], 'nonzero', 'rgba(255,0,0,0.5)']]);
  assert.deepEqual(ctx.calls.at(-1), ['x', 2, 0, 0, 1, 10, 20]);
});

test('그리기: 선은 부르기 전 격자로 긋고 점만 도형 격자로 옮긴다(굵기는 슬라이드 px)', () => {
  const ctx = fakeCtx([2, 0, 0, 2, 100, 0]);
  const line = [3, ['#', '#010203', 1], 'dash', 'r', 'b', null, null];
  drawPptx(ctx, { w: 100, h: 100, c: [['x', [2, 0, 0, 1, 10, 20]], ['s', 'M0 0 L10 0 L10 5', line]] });
  assert.deepEqual(strokes(ctx), [['s', [['M', 10, 20], ['L', 30, 20], ['L', 30, 25]], 3]]);
  assert.deepEqual(ctx.calls.find((c) => c[0] === 'd'), ['d', 12, 9]); // 4·3 × 굵기 3
  assert.deepEqual(ctx.calls.filter((c) => c[0] === 'x'), [['x', 2, 0, 0, 2, 100, 0], ['x', 2, 0, 0, 2, 100, 0]]);
});

test('그리기: 화살표 자리만큼 선을 자르고 끝을 같은 색으로 칠한다', () => {
  const ctx = fakeCtx();
  const end = ['triangle', 'med', 'lg'];
  drawPptx(ctx, { w: 100, h: 100, c: [['s', 'M0 0 L100 0', [2, ['#', '#0000ff', 1], null, 'b', 'r', null, end]]] });
  const [s, head] = [strokes(ctx)[0], fills(ctx)[0]];
  assert.deepEqual(s, ['s', [['M', 0, 0], ['L', 90, 0]], 2]); // 길이 5 × 굵기 2
  assert.deepEqual(head, ['f', [['M', 100, 0], ['L', 90, 3], ['L', 90, -3], ['Z']], undefined, 'rgba(0,0,255,1)']);
  assert.equal(ctx.strokeStyle, 'rgba(0,0,255,1)');
});

test('그리기: 머리 화살표는 시작 점을 당기고 열린 화살표는 선을 자르지 않는다', () => {
  const ctx = fakeCtx();
  drawPptx(ctx, { w: 100, h: 100, c: [['s', 'M0 0 L100 0', [2, ['#', '#000000', 1], null, 'r', 'r', ['arrow', 'sm', 'med'], null]]] });
  // 선은 그대로이고(마지막 획), 열린 화살표는 시작 점에서 뒤로 6px 벌어진 4px 날개 두 획이다.
  assert.deepEqual(strokes(ctx), [
    ['s', [['M', 0, 0], ['L', 6, -2]], 2],
    ['s', [['M', 0, 0], ['L', 6, 2]], 2],
    ['s', [['M', 0, 0], ['L', 100, 0]], 2],
  ]);
  const ctx2 = fakeCtx();
  drawPptx(ctx2, { w: 100, h: 100, c: [['s', 'M0 0 L100 0', [2, ['#', '#000000', 1], null, 'r', 'r', ['triangle', 'sm', 'med'], null]]] });
  assert.deepEqual(strokes(ctx2)[0], ['s', [['M', 6, 0], ['L', 100, 0]], 2]);
});

test('그리기: 닫힌 조각과 한 점짜리 조각에는 화살표를 붙이지 않는다', () => {
  const ctx = fakeCtx();
  const line = [2, ['#', '#000000', 1], null, 'b', 'r', null, ['triangle', 'med', 'med']];
  drawPptx(ctx, { w: 100, h: 100, c: [['s', 'M0 0 L10 0 L10 10 Z M50 50', line]] });
  assert.deepEqual(strokes(ctx), [['s', [['M', 0, 0], ['L', 10, 0], ['L', 10, 10], ['Z'], ['M', 50, 50]], 2]]);
  assert.equal(fills(ctx).length, 0);
});

test('그리기: 곡선 위의 화살표도 길이만큼 자른다', () => {
  const ctx = fakeCtx();
  drawPptx(ctx, { w: 100, h: 100, c: [['s', 'M0 0 C100 0 100 100 0 100', [2, ['#', '#000000', 1], null, 'b', 'r', null, ['triangle', 'med', 'med']]]] });
  const g = strokes(ctx)[0][1][1];
  assert.equal(g[0], 'C');
  // 끝 (0,100)에서 6px 들어간 점이 끝 점이고 시작 점은 그대로다.
  assert.ok(Math.hypot(g[5], g[6] - 100) > 5.5 && Math.hypot(g[5], g[6] - 100) < 6.5, `끝 점 ${g[5]},${g[6]}`);
  assert.deepEqual(strokes(ctx)[0][1][0], ['M', 0, 0]);
});

test('그리기: 타원 방사형은 자른 뒤 세로 눈금을 바꿔 원으로 칠한다', () => {
  const ctx = fakeCtx();
  const paint = ['r', [50, 50, 0, 50, 50, 40, 20], [0, '#ffffff', 1, 1, '#0000ff', 1]];
  drawPptx(ctx, { w: 100, h: 100, c: [['f', 'M0 0 L100 0 L100 100 L0 100 Z', paint]] });
  const names = ctx.calls.map((c) => c[0]);
  assert.deepEqual(names, ['x', 'S', 'c', 't', 'k', 'fr', 'R', 'x']);
  assert.deepEqual(ctx.calls[3], ['t', 50, 50]);
  assert.deepEqual(ctx.calls[4], ['k', 1, 0.5]);
  assert.deepEqual(ctx.calls[5].slice(0, 3), ['fr', -100000, -100000]);
});

test('그리기: 원 방사형·선형·사각 경로는 각자 자기 모양으로 칠한다', () => {
  const ctx = fakeCtx();
  const d = 'M0 0 L100 0 L100 100 L0 100 Z';
  drawPptx(ctx, { w: 100, h: 100, c: [
    ['f', d, ['r', [50, 50, 0, 50, 50, 40, 40], [0, '#ffffff', 1, 1, '#0000ff', 1]]],
    ['f', d, ['l', [0, 0, 100, 0], [0, '#ffffff', 1, 1, '#ff0000', 1]]],
  ] });
  assert.equal(fills(ctx).length, 2);
  // 사각 경로: 띠마다 사각 하나, 바깥(끝 색)부터.
  const ctx2 = fakeCtx();
  drawPptx(ctx2, { w: 100, h: 100, c: [['f', d, ['g', [50, 50, 0, 50, 50, 50, 50], [0, '#ffffff', 1, 1, '#000000', 1]]]] });
  const bands = ctx2.calls.filter((c) => c[0] === 'f');
  assert.equal(bands.length, 49);
  assert.deepEqual(bands[0][1].map((o) => o.slice(0, 3).map((v) => (typeof v === 'number' ? +v.toFixed(2) : v))), [['M', 0, 0], ['L', 100, 0], ['L', 100, 100], ['L', 0, 100], ['Z']]);
  assert.equal(bands[0][3], 'rgba(0,0,0,1)');
  assert.equal(bands.at(-1)[3], 'rgba(255,255,255,1)');
});

test('그리기: 자르기는 저장·복원 사이에 있고 건너뛴 것은 알린다', () => {
  const ctx = fakeCtx();
  const skips = [];
  drawPptx(ctx, { w: 100, h: 100, c: [['S'], ['c', 'M0 0 L1 1 Z'], ['k', 'effects'], ['f', 'M0 0 L1 1 Z', ['#', '#ffffff', 1]], ['R']] }, { onSkip: (r) => skips.push(r) });
  assert.deepEqual(ctx.calls.map((c) => c[0]).filter((n) => n !== 'x'), ['S', 'c', 'f', 'R']);
  assert.deepEqual(skips, ['effects']);
});

test('그리기: 없는 그림은 건너뛰고 알리고, 주어진 그림은 잘라 늘려 그린다', () => {
  const ctx = fakeCtx();
  const skips = [];
  const list = { w: 100, h: 100, c: [['x', [1, 0, 0, 1, 5, 5]], ['i', 'ppt/media/image1.png', [0, 0, 50, 40], [0.1, 0, 0.5, 0.25], 0.5]] };
  drawPptx(ctx, list, { onSkip: (r) => skips.push(r) });
  assert.deepEqual(skips, ['image:ppt/media/image1.png']);
  assert.deepEqual(ctx.calls, [['x', 1, 0, 0, 1, 0, 0]]); // 그림이 없으면 아무것도 그리지 않는다
  const img = { naturalWidth: 200, naturalHeight: 100 };
  const ctx2 = fakeCtx();
  drawPptx(ctx2, list, { image: () => img, onSkip: (r) => skips.push(r) });
  assert.deepEqual(skips, ['image:ppt/media/image1.png']);
  assert.deepEqual(ctx2.calls[0], ['x', 1, 0, 0, 1, 5, 5]);
  assert.deepEqual(ctx2.calls[1], ['S']);
  // 원래 200×100에서 왼쪽 10%·오른쪽 50%·아래 25%를 자르고 50×40으로 늘린다.
  assert.deepEqual(ctx2.calls[2], ['di', 20, 0, 80, 75, 0, 0, 50, 40]);
  assert.equal(ctx2.globalAlpha, 1);
});

test('그리기: 사각 명령은 채우고 두르고, 그림 선은 건너뛴다', () => {
  const ctx = fakeCtx();
  const skips = [];
  drawPptx(ctx, { w: 100, h: 100, c: [
    ['r', [1, 2, 30, 40], ['#', '#00ff00', 1], [1.5, ['#', '#000000', 1], null, 'b', 'm', null, null]],
    ['s', 'M0 0 L10 0', [1, ['t', 'ppt/media/a.png', [0, 0], [4, 4], '', 1], null, 'b', 'm', null, null]],
  ] }, { onSkip: (r) => skips.push(r) });
  assert.deepEqual(fills(ctx)[0][1], [['R', 1, 2, 30, 40]]);
  assert.deepEqual(strokes(ctx)[0], ['s', [['M', 1, 2], ['L', 31, 2], ['L', 31, 42], ['L', 1, 42], ['Z']], 1.5]);
  assert.equal(strokes(ctx).length, 1);
  assert.deepEqual(skips, ['line-image']);
});

test('그리기: 대시 이름 대신 수가 오면 굵기의 배수로 쓴다', () => {
  const ctx = fakeCtx();
  drawPptx(ctx, { w: 100, h: 100, c: [['s', 'M0 0 L10 0', [2, ['#', '#000000', 1], [5, 2, 1], 's', 'm', null, null]]] });
  assert.deepEqual(ctx.calls.find((c) => c[0] === 'd'), ['d', 10, 4, 2]);
});

test('그리기: 글자는 잴 때 쓴 글꼴 그대로 부르기 전 격자 × 도형 격자에서 baseline에 그린다', () => {
  const ctx = fakeCtx([2, 0, 0, 2, 0, 0]);
  const font = 'italic 700 21.333px "맑은 고딕", "Noto Sans KR", sans-serif';
  drawPptx(ctx, { w: 100, h: 100, c: [
    ['x', [1, 0, 0, 1, 10, 20]],
    ['T', '안녕 abc', 5, 30, font, '#102030', 0.5, 1.5, 0, 1, null, []],
  ] });
  assert.deepEqual(ctx.calls[0], ['x', 2, 0, 0, 2, 20, 40]);
  const t = ctx.calls.find((c) => c[0] === 'ft');
  assert.deepEqual(t, ['ft', '안녕 abc', 5, 30, font, 'rgba(16,32,48,0.5)', 'rtl', undefined, undefined, 'left', 'alphabetic']);
  assert.equal(ctx.calls.filter((c) => c[0] === 'S').length, ctx.calls.filter((c) => c[0] === 'R').length);
});

test('그리기: 글자 하나에서 자간·커닝을 켜고 밑줄·취소선·외곽선도 같은 색으로 긋는다', () => {
  const ctx = fakeCtx();
  ctx.letterSpacing = '0px';
  ctx.fontKerning = 'auto';
  drawPptx(ctx, { w: 100, h: 100, c: [
    ['T', 'Hi', 0, 20, '16px sans-serif', '#ff0000', 1, 2, 1, 0, 1.5, [[0, 18, 22, 1, 0], [0, 18, 15, 1, 2]]],
  ] });
  const t = ctx.calls.find((c) => c[0] === 'ft');
  assert.equal(t[7], '2px');
  assert.equal(t[8], 'normal');
  assert.deepEqual(ctx.calls.find((c) => c[0] === 'st'), ['st', 'Hi', 0, 20, 1.5, 'rgba(255,0,0,1)']);
  assert.deepEqual(strokes(ctx), [['s', [['M', 0, 22], ['L', 18, 22]], 1], ['s', [['M', 0, 15], ['L', 18, 15]], 1]]);
  assert.deepEqual(ctx.calls.filter((c) => c[0] === 'd'), [['d'], ['d', 3, 2]]);
  // 자간과 커닝은 글자 하나에만 걸린다: 끝나면 글꼴 상태를 돌려 놓는다
  assert.equal(ctx.calls.at(-1)[0], 'x');
});

test('그리기: 차트 자리는 틀 격자로 틀 사각형에 잘라 drawChart에 넘기고, 없으면 건너뛴 이유를 알린다', () => {
  const ctx = fakeCtx([2, 0, 0, 2, 0, 0]);
  const got = [];
  const slot = ['C', 1, 7, [0, 0, 300, 200]];
  drawPptx(ctx, { w: 100, h: 100, c: [['x', [1, 0, 0, 1, 10, 20]], slot] }, {
    drawChart: (s) => got.push([s, ctx.calls.filter((c) => c[0] === 'x').at(-1)]),
  });
  assert.deepEqual(got, [[{ index: 1, id: 7, x: 0, y: 0, w: 300, h: 200 }, ['x', 2, 0, 0, 2, 20, 40]]]);
  assert.deepEqual(ctx.calls.find((c) => c[0] === 'c'), ['c', [['R', 0, 0, 300, 200]], undefined]);
  const skips = [];
  drawPptx(fakeCtx(), { w: 100, h: 100, c: [slot] }, { onSkip: (r) => skips.push(r) });
  assert.deepEqual(skips, ['chart']);
});

test('그리기: 바둑판 채움은 그림 원래 크기에 배율을 곱한 조각을 배율만큼 크게 베껴 반복 무늬로 쓴다', () => {
  const sheets = [];
  globalThis.OffscreenCanvas = class {
    constructor(w, h) { this.width = w; this.height = h; this.calls = []; sheets.push(this); }
    getContext() { const c = this.calls; return { setTransform: (...v) => c.push(['x', ...v]), drawImage: (...v) => c.push(['di', ...v.slice(1)]) }; }
  };
  try {
    const ctx = fakeCtx([2, 0, 0, 2, 0, 0]);
    const patterns = [];
    ctx.createPattern = (cv, rep) => { const p = { cv, rep, setTransform(m) { this.m = m.v ?? m; } }; patterns.push(p); return p; };
    const img = { naturalWidth: 8, naturalHeight: 4 };
    // 조각 = 8×4 그림의 2배 × 3배 = 16×12 px, 원점은 (5, 6), 지금 격자가 2배라 조각은 2배(배율 2)로 베낀다.
    drawPptx(ctx, { w: 100, h: 100, c: [['f', 'M0 0 L100 0 L100 100 Z', ['t', 'a.png', [5, 6], [2, 3], 'none', 1]]] }, { image: () => img });
    assert.equal(sheets.length, 1);
    assert.deepEqual([sheets[0].width, sheets[0].height], [32, 24]);
    // 베낀 조각 안에서 그림이 통째로 조각 크기(배율 포함)로 늘어난다
    assert.deepEqual(sheets[0].calls[0], ['x', 4, 0, 0, 6, 0, 0]);
    assert.equal(patterns.length, 1);
    assert.equal(patterns[0].rep, 'repeat');
    assert.deepEqual(patterns[0].m, [0.5, 0, 0, 0.5, 5, 6]);
  } finally {
    delete globalThis.OffscreenCanvas;
  }
});
