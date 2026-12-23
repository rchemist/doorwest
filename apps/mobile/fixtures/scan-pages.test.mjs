// 쪽 정리 모델(scan-pages.ts) 시험: 옮기기·경계·빼기·되돌리기(자리까지)·펴기 스위치.
// 사용: cd apps/mobile && node --test fixtures/scan-pages.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { initPages, pageCount, movePage, removePage, canUndo, lastRemoved, undoRemove, setDewarp, dewarpCacheKey, keepFlat, dewarpInput } = await import(
  join(app, 'src/scan-pages.ts')
);

const nums = (s) => s.order.map((p) => p.n);
const paths3 = ['/tmp/s1.jpg', '/tmp/s2.jpg', '/tmp/s3.jpg'];

test('초기: 촬영 순서 번호가 1부터 붙고, 펴기는 꺼짐', () => {
  const s = initPages(paths3);
  assert.deepEqual(nums(s), [1, 2, 3]);
  assert.equal(pageCount(s), 3);
  assert.equal(s.dewarp, false);
  assert.deepEqual(s.removed, []);
  // 번호와 경로가 짝을 이룬다
  assert.deepEqual(s.order.map((p) => p.path), paths3);
  // 마지막 선택이 켜져 있던 스캔이면 화면이 true를 넘긴다
  assert.equal(initPages(paths3, true).dewarp, true);
});

test('옮기기: 앞으로·뒤로 한 칸, 번호는 쪽에 붙어 다닌다', () => {
  const s = initPages(paths3);
  const moved = movePage(s, 1, -1); // 2쪽을 1쪽 앞으로
  assert.deepEqual(nums(moved), [2, 1, 3]);
  assert.deepEqual(moved.order.map((p) => p.path), ['/tmp/s2.jpg', '/tmp/s1.jpg', '/tmp/s3.jpg']);
  const back = movePage(moved, 0, 1); // 다시 뒤로
  assert.deepEqual(nums(back), [1, 2, 3]);
  // 원래 상태는 그대로(되돌리기 가능한 모델)
  assert.deepEqual(nums(s), [1, 2, 3]);
});

test('옮기기 경계: 맨 앞의 앞으로, 맨 뒤의 뒤로는 못 옮긴다(null)', () => {
  const s = initPages(paths3);
  assert.equal(movePage(s, 0, -1), null);
  assert.equal(movePage(s, 2, 1), null);
  // 빈 목록·범위 밖도 안전
  assert.equal(movePage(initPages([]), 0, 1), null);
  assert.equal(movePage(s, 5, 1), null);
  assert.equal(movePage(s, -1, -1), null);
});

test('빼기: 자리를 기억하고, 되돌리면 원래 자리로 돌아온다', () => {
  let s = initPages(paths3);
  s = removePage(s, 1); // 2쪽을 뺀다
  assert.deepEqual(nums(s), [1, 3]);
  assert.equal(canUndo(s), true);
  assert.equal(lastRemoved(s)?.page.n, 2);
  assert.equal(lastRemoved(s)?.at, 1); // 뺐을 때 자리(0부터) — 알림 문구는 at+1로 "2쪽을 뺐어요"
  s = undoRemove(s);
  assert.deepEqual(nums(s), [1, 2, 3]);
  assert.equal(canUndo(s), false);
  assert.equal(lastRemoved(s), null);
  assert.equal(undoRemove(s), null); // 되돌릴 게 없으면 null
});

test('빼기 되돌리기: 옮긴 뒤 빼도 그 순서의 자리로 돌아온다', () => {
  let s = initPages(paths3);
  s = movePage(s, 1, -1); // [2,1,3]
  s = removePage(s, 2); // 3쪽(지금 순서의 끝)을 뺀다 → [2,1]
  assert.deepEqual(nums(s), [2, 1]);
  s = undoRemove(s);
  assert.deepEqual(nums(s), [2, 1, 3]);
});

test('빼기 여러 번: 되돌리기는 마지막 것부터 한 번에 하나', () => {
  let s = initPages(paths3);
  s = removePage(s, 1); // 2쪽 → [1,3]
  s = removePage(s, 1); // 3쪽 → [1]
  assert.deepEqual(nums(s), [1]);
  s = undoRemove(s);
  assert.deepEqual(nums(s), [1, 3]);
  assert.equal(lastRemoved(s)?.page.n, 2);
  assert.equal(lastRemoved(s)?.at, 1); // 2쪽은 뺐을 때 2번째 자리(1, 0부터)에 있었다
  s = undoRemove(s);
  assert.deepEqual(nums(s), [1, 2, 3]);
});

test('빼기 경계: 범위 밖은 null, 다 빼면 0쪽(되돌리기는 남는다)', () => {
  let s = initPages(['/tmp/one.jpg']);
  assert.equal(removePage(s, 1), null); // 없는 자리
  s = removePage(s, 0);
  assert.equal(pageCount(s), 0);
  assert.equal(canUndo(s), true);
  s = undoRemove(s);
  assert.deepEqual(nums(s), [1]);
});

test('펴기 스위치: 바꾸면 새 상태, 같은 값이면 그 상태를 돌려준다', () => {
  let s = initPages(paths3);
  s = setDewarp(s, true);
  assert.equal(s.dewarp, true);
  assert.equal(setDewarp(s, true), s); // 같은 값이면 새로 만들지 않는다
  s = setDewarp(s, false);
  assert.equal(s.dewarp, false);
  // 스위치를 바꿔도 쪽 목록은 그대로다
  assert.deepEqual(nums(s), [1, 2, 3]);
});

// ── 쪽 판정: 편 쪽의 글자 수가 원본의 85% 미만이면 원본 쪽을 쓴다 ──
const lines = (...texts) => texts.map((text) => ({ text, x: 0, y: 0, w: 0.1, h: 0.02 }));
const chars = (ls) => ls.reduce((n, l) => n + l.text.length, 0);

test('쪽 판정: 편 쪽 글자가 원본의 85% 이상이면 편 쪽을 쓴다', () => {
  const orig = lines('가'.repeat(20)); // 원본 20자
  assert.equal(chars(orig), 20);
  assert.equal(keepFlat(lines('가'.repeat(20)), orig), true); // 20/20
  assert.equal(keepFlat(lines('가'.repeat(17)), orig), true); // 17/20 = 85% (경계: 미만이 아니므로 편 쪽)
  assert.equal(keepFlat(lines('가'.repeat(16)), orig), false); // 16/20 = 80% < 85% → 원본
  assert.equal(keepFlat(lines('가'), orig), false); // 1/20 → 원본
});

test('쪽 판정: 원본이 빈 쪽이면 편 쪽을 잃지 않고, 편 쪽이 텅 비면 원본으로', () => {
  assert.equal(keepFlat([], []), true); // 둘 다 못 읽은 쪽: 펴서 잃은 게 없다
  assert.equal(keepFlat(lines('가나다'), []), true); // 원본에 글자가 없었으니 편 쪽이 못하다 볼 수 없다
  assert.equal(keepFlat([], lines('가나다')), false); // 펴서 글자를 모두 잃었다 → 원본
});

// ── 펴기 캐시 키(정밀 한 방식뿐이므로 경로가 키다) ──
test('캐시 키: 같은 쪽은 같은 키, 다른 쪽은 다른 키다', () => {
  assert.equal(dewarpCacheKey('/tmp/s1.jpg'), dewarpCacheKey('/tmp/s1.jpg'));
  assert.notEqual(dewarpCacheKey('/tmp/s1.jpg'), dewarpCacheKey('/tmp/s2.jpg'));
  // '|'가 들어간 경로도 그대로 키가 된다
  assert.notEqual(dewarpCacheKey('/tmp/1|precise'), dewarpCacheKey('/tmp/1'));
});

test('펴기 입력: 정밀은 모서리를 자동으로 잡은 쪽의 원본 사진을 framed=false로 편다', () => {
  // 자동으로 자른 쪽에 남은 배경을 쪽 안으로 끌어 들이면 안 된다.
  const photoByBase = new Map([['/tmp/s1.crop.jpg', '/tmp/s1.jpg']]);
  assert.deepEqual(dewarpInput('precise', false, '/tmp/s1.crop.jpg', photoByBase), { path: '/tmp/s1.jpg', framed: false });
  // 못 잘라 기본 쪽이 사진 그대로인 쪽도 원본 사진 기준(framed=false)
  assert.deepEqual(dewarpInput('precise', false, '/tmp/s2.jpg', new Map([['/tmp/s2.jpg', '/tmp/s2.jpg']])), { path: '/tmp/s2.jpg', framed: false });
});

test('펴기 입력: 쪽에 맞게 자른 쪽과 기본 방식은 자른 쪽을 framed 기본값으로 편다', () => {
  const photoByBase = new Map([['/tmp/s1.crop.jpg', '/tmp/s1.jpg']]);
  // 모서리를 고친 쪽은 다시 자른 쪽이 쪽에 딱 맞다
  assert.deepEqual(dewarpInput('precise', true, '/tmp/s1.crop.jpg', photoByBase), { path: '/tmp/s1.crop.jpg', framed: undefined });
  // 원본 짝이 없는 쪽(OS 스캐너, 임시 폴더에 못 쓴 가져온 사진)
  assert.deepEqual(dewarpInput('precise', false, '/tmp/scan-1.jpg', photoByBase), { path: '/tmp/scan-1.jpg', framed: undefined });
  assert.deepEqual(dewarpInput('precise', false, 'picked:1', photoByBase), { path: 'picked:1', framed: undefined });
  // 기본 방식(S)은 자른 쪽(원본 사진은 Rust의 page_framed 가드가 거절한다)
  assert.deepEqual(dewarpInput('basic', false, '/tmp/s1.crop.jpg', photoByBase), { path: '/tmp/s1.crop.jpg', framed: undefined });
});
