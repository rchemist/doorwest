// 썸네일 시험: 순수 로직(크기 맞춤·캐시·백필 순서·중단·실패 제외)을 가짜 의존성으로.
// 사용: cd apps/mobile && node --test fixtures/thumbs.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const T = await import(join(app, 'src', 'thumbs.ts'));

const tick = (n = 3) => (async () => { for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0)); })();

const makeDeps = (over = {}) => {
  const saved = new Map();
  const thumbs = new Map(); // readThumb 저장소
  const renders = [];
  const revoked = [];
  const qualities = [];
  const idleQueue = [];
  let nUrl = 0;
  let current = null;
  let failSave = false;
  const deps = {
    saveThumb: async (id, jpeg) => { if (failSave) throw new Error('disk full'); saved.set(id, jpeg); },
    readThumb: async (id) => thumbs.get(id) ?? null,
    readDoc: async () => new Uint8Array([1, 2, 3]),
    renderPage: async (meta) => {
      renders.push(meta.id);
      if (over.render) return over.render(meta);
      return { width: 800, height: 600 };
    },
    objectUrl: () => `blob:u${++nUrl}`,
    revokeUrl: (u) => { revoked.push(u); },
    scheduleIdle: (cb) => {
      idleQueue.push(cb);
      return () => { const i = idleQueue.indexOf(cb); if (i >= 0) idleQueue.splice(i, 1); };
    },
    now: () => 9999,
    currentMeta: () => current,
    createCanvas: (w, h) => ({
      width: w,
      height: h,
      getContext: () => ({ fillStyle: '', fillRect() {}, drawImage() {} }),
    }),
    encodeCanvas: async (c, q) => {
      qualities.push(q);
      if (over.encode) return over.encode(c, q);
      return new Uint8Array(Math.max(1, c.width * c.height));
    },
  };
  const fireIdle = () => { const cb = idleQueue.shift(); if (cb) cb(); };
  return {
    deps, saved, thumbs, renders, revoked, qualities, idleQueue, fireIdle,
    setCurrent: (m) => { current = m; },
    setFailSave: (v) => { failSave = v; },
  };
};

const meta = (id, thumb) => ({ id, name: `${id}.hwp`, source: 'picker', opened_at: 1, modified_at: 2, ...(thumb ? { thumb } : {}) });

// ── 크기 맞춤 ─────────────────────────────────────────────
test('긴 변 240, 비율 유지, 작은 그림은 키우지 않음', () => {
  assert.deepEqual(T.thumbFit(800, 600), { width: 240, height: 180 });
  assert.deepEqual(T.thumbFit(600, 800), { width: 180, height: 240 });
  assert.deepEqual(T.thumbFit(1000, 1000), { width: 240, height: 240 });
  assert.deepEqual(T.thumbFit(100, 50), { width: 100, height: 50 });
  assert.deepEqual(T.thumbFit(240, 100), { width: 240, height: 100 });
  assert.deepEqual(T.thumbFit(0, 10), { width: 0, height: 0 });
  assert.deepEqual(T.thumbFit(-5, 10), { width: 0, height: 0 });
});

// ── 저장·알림 ─────────────────────────────────────────────
test('makeThumbFromCanvas: 240에 맞춰 저장하고 준비됨을 알림', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  const seen = [];
  const stamps = [];
  const off = api.onThumbReady((id, stamp) => { seen.push(id); stamps.push(stamp); });
  let canvasSize = null;
  f.deps.createCanvas = (w, h) => {
    canvasSize = [w, h];
    return { width: w, height: h, getContext: () => ({ fillStyle: '', fillRect() {}, drawImage() {} }) };
  };
  await api.makeThumbFromCanvas('a', { width: 800, height: 600 });
  assert.deepEqual(canvasSize, [240, 180]);
  assert.ok(f.saved.get('a') instanceof Uint8Array);
  assert.deepEqual(seen, ['a']);
  assert.deepEqual(stamps, [9999]); // 받는 쪽이 메타 thumb을 이 값으로 바꿔 thumbUrl이 새 그림을 읽는다
  off();
  await api.makeThumbFromCanvas('a', { width: 800, height: 600 });
  assert.deepEqual(seen, ['a']); // 구독 취소 뒤에는 안 옴
});

test('makeThumbFromCanvas: 크기 없는 그림은 저장하지 않음', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  const seen = [];
  api.onThumbReady((id) => seen.push(id));
  await api.makeThumbFromCanvas('a', { width: 0, height: 0 });
  assert.equal(f.saved.has('a'), false);
  assert.deepEqual(seen, []);
});

test('200KB가 넘으면 품질을 낮춰 다시 시도하고 그래도 크면 저장하지 않음', async () => {
  const f = makeDeps({ encode: () => new Uint8Array(300 * 1024) });
  const api = T.createThumbs(f.deps);
  await api.makeThumbFromCanvas('a', { width: 800, height: 600 });
  assert.deepEqual(f.qualities, [0.7, 0.4]);
  assert.equal(f.saved.has('a'), false);
});

// ── 캐시 ───────────────────────────────────────────────────
test('thumbUrl: 없으면 null, 있으면 캐시, 바뀌면 옛 주소를 거둠', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  let reads = 0;
  f.deps.readThumb = async (id) => { reads++; return f.thumbs.get(id) ?? null; };
  assert.equal(await api.thumbUrl(meta('a')), null);
  assert.equal(reads, 0); // thumb 없으면 읽지도 않음
  f.thumbs.set('a', new Uint8Array([9]));
  const m1 = meta('a', 100);
  const u1 = await api.thumbUrl(m1);
  assert.ok(u1?.startsWith('blob:'));
  assert.equal(await api.thumbUrl(m1), u1); // 캐시 적중
  assert.equal(reads, 1);
  const u2 = await api.thumbUrl(meta('a', 200)); // 새 thumb
  assert.notEqual(u2, u1);
  assert.deepEqual(f.revoked, [u1]); // 옛 주소 거둠
  f.thumbs.delete('a');
  assert.equal(await api.thumbUrl(meta('a', 300)), null);
});

// ── 첫 쪽 렌더 ─────────────────────────────────────────────
test('renderFirstPageThumb: 못 그리면 false, 저장 실패도 false', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  f.deps.renderPage = async () => null;
  assert.equal(await api.renderFirstPageThumb(meta('a')), false);
  assert.equal(f.saved.has('a'), false);
  f.deps.renderPage = async () => { throw new Error('boom'); };
  assert.equal(await api.renderFirstPageThumb(meta('a')), false);
  f.deps.renderPage = async () => ({ width: 100, height: 100 });
  f.setFailSave(true);
  assert.equal(await api.renderFirstPageThumb(meta('a')), false);
  f.setFailSave(false);
  assert.equal(await api.renderFirstPageThumb(meta('a')), true);
  assert.ok(f.saved.has('a'));
});

// ── 백필 ───────────────────────────────────────────────────
test('백필: 썸네일 없는 문서만 순서대로 하나씩, 멈추면 중단', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  const ms = [meta('a'), meta('b', 50), meta('c')];
  api.startThumbBackfill(ms);
  await tick();
  assert.equal(f.idleQueue.length, 1);
  f.fireIdle(); // a 렌더
  await tick(10);
  assert.deepEqual(f.renders, ['a']);
  assert.equal(ms[0].thumb, 9999); // 끝난 문서는 표시해 같은 실행에서 다시 그리지 않음
  assert.equal(f.idleQueue.length, 1); // 다음 차례 대기
  api.stopThumbBackfill(); // c 전에 멈춤
  await tick();
  assert.deepEqual(f.renders, ['a']);
  assert.equal(f.idleQueue.length, 0);
});

test('백필: 멈춘 뒤 다시 시작하면 이어서, 실패한 id는 다시 시도하지 않음', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  const baseRender = f.deps.renderPage;
  f.deps.renderPage = async (m) => {
    if (m.id === 'bad') { f.renders.push(m.id); return null; }
    return baseRender(m);
  };
  const ms = [meta('a'), meta('bad'), meta('c')];
  api.startThumbBackfill(ms);
  await tick();
  f.fireIdle();
  await tick(10);
  api.stopThumbBackfill();
  await tick();
  api.startThumbBackfill(ms); // 이어서: bad 실패, c 진행
  await tick();
  f.fireIdle();
  await tick(10);
  f.fireIdle();
  await tick(10);
  assert.ok(f.renders.includes('c'));
  const badCount = f.renders.filter((id) => id === 'bad').length;
  assert.equal(badCount, 1); // 실패는 세션이 기억해 다시 시도하지 않음
  api.stopThumbBackfill();
});

test('백필: 도중 두 번째 start는 목록만 바꿈', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  api.startThumbBackfill([meta('a'), meta('b')]);
  await tick();
  api.startThumbBackfill([meta('z')]); // 돌고 있으므로 목록만 교체
  f.fireIdle();
  await tick(10);
  assert.deepEqual(f.renders, ['z']);
  api.stopThumbBackfill();
});

test('백필: ThumbDeferred는 실패로 치지 않고 다음 start에서 다시 시도', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  let defer = true;
  f.deps.renderPage = async (m) => {
    f.renders.push(m.id);
    if (m.id === 'off' && defer) throw new T.ThumbDeferred();
    return { width: 100, height: 100 };
  };
  api.startThumbBackfill([meta('off'), meta('a')]);
  await tick();
  f.fireIdle();
  await tick(10);
  f.fireIdle();
  await tick(10);
  assert.ok(f.renders.includes('a'));
  defer = false;
  api.startThumbBackfill([meta('off')]);
  await tick();
  f.fireIdle();
  await tick(10);
  assert.equal(f.renders.filter((id) => id === 'off').length, 2); // 미룸은 다시 시도됨
  api.stopThumbBackfill();
});

// ── 뷰어 후크 ──────────────────────────────────────────────
test('thumbAfterFirstPage: 새 thumb이면 건너뛰고, 화면이 바뀌면 저장하지 않음', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  f.setCurrent(meta('a', 100)); // thumb(100) >= modified_at(2): 신선
  let scheduled = 0;
  const orig = f.deps.scheduleIdle;
  f.deps.scheduleIdle = (cb) => { scheduled++; return orig(cb); };
  api.thumbAfterFirstPage(() => ({ width: 100, height: 100 }));
  assert.equal(scheduled, 0);
  const stale = meta('a'); // thumb 없음
  stale.modified_at = 200;
  f.setCurrent(stale);
  let canvasCalls = 0;
  api.thumbAfterFirstPage(() => { canvasCalls++; return { width: 100, height: 100 }; });
  assert.equal(scheduled, 1);
  f.setCurrent(null); // 한가해지기 전에 다른 화면으로
  f.fireIdle();
  await tick();
  assert.equal(canvasCalls, 0);
  assert.equal(f.saved.has('a'), false);
});

test('thumbAfterSave: 새 thumb이어도 다시 만듦', async () => {
  const f = makeDeps();
  const api = T.createThumbs(f.deps);
  const m = meta('a', 100);
  f.setCurrent(m);
  api.thumbAfterSave(() => ({ width: 400, height: 400 }));
  f.fireIdle();
  await tick(10);
  assert.ok(f.saved.has('a'));
});
