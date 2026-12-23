// 자동 촬영 상태 기계 순수 단위 테스트. 실행: apps/mobile 에서 `node --test fixtures/capture-auto.test.mjs`
// 시각은 시험이 직접 넘긴다(실 타이머 없음): 100ms 간격으로 프레임을 밀어 넣는다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { step, initialState, applyShot } from '../src/capture-auto.ts';

// 화면 가운데의 안정된 윤곽(왼위→오위→오아→왼아, 0~1).
const Q = [0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
const stable = { quad: Q, motion: 0, sharp: 0.8 };
const none = { quad: null, motion: 0, sharp: 0 };
const diag = Math.SQRT2; // 미리보기 대각선(0~1 단위). 한도: 1.5% = 0.0212, 다시 찍기 15% = 0.2121

/** 일정 간격(기본 100ms)으로 프레임을 밀어 넣고 (찍힘 목록, hint 목록, 마지막 상태)를 돌려준다. */
function feed(state, frames, t0 = 1000, everyMs = 100) {
  const shots = [];
  const hints = [];
  let s = state;
  frames.forEach((f, i) => {
    const r = step(s, f, t0 + i * everyMs);
    s = r.state;
    if (r.shoot) shots.push(i);
    hints.push(r.hint);
  });
  return { shots, hints, s };
}

test('윤곽이 없으면 조용히 기다린다', () => {
  const r = feed(initialState(), Array.from({ length: 20 }, () => none));
  assert.deepEqual(r.shots, []);
  assert.ok(r.hints.every((h) => h === 'none'), String(r.hints));
});

test('안정 0.8초 + 세기 0.5초 뒤 딱 한 번 찍는다', () => {
  const r = feed(initialState(), Array.from({ length: 30 }, () => stable));
  // 창이 0.8초 차는 9번째 프레임부터 세기 시작 → 0.5초 뒤(14번째 무렵) 한 번.
  assert.equal(r.shots.length, 1);
  const at = r.shots[0];
  assert.ok(at >= 12 && at <= 16, `shot at ${at}`);
  assert.equal(r.hints[at], 'shot');
  // 세는 동안(직전 몇 프레임)은 hold였다.
  assert.ok(r.hints.slice(at - 3, at).every((h) => h === 'hold'), String(r.hints.slice(0, at)));
});

test('프레임 간격이 0.8초를 나누지 않아도 창이 찬다(130ms 간격)', () => {
  // 실제 카메라는 10/s 안팎이라 0.8초 경계에 딱 떨어지지 않는다. 창 필터에 여유가 없으면 가장
  // 오래된 표본이 0.8초를 채우지 못해 영원히 못 찍는다.
  const r = feed(initialState(), Array.from({ length: 30 }, () => stable), 1000, 130);
  assert.equal(r.shots.length, 1, JSON.stringify(r.shots));
  assert.ok(r.shots[0] >= 10 && r.shots[0] <= 20, `shot at ${r.shots[0]}`);
});

test('손 떨림(motion)이 큰 프레임은 세기를 깬다', () => {
  const frames = Array.from({ length: 20 }, (_, i) => (i === 10 ? { quad: Q, motion: 0.16, sharp: 0.8 } : stable));
  const r = feed(initialState(), frames);
  assert.deepEqual(r.shots, []);
  assert.ok(r.hints.every((h) => h === 'hold'), String(r.hints));
});

test('선명도는 창의 중앙값과 비교한다(상대 판정)', () => {
  const blurry = { quad: Q, motion: 0, sharp: 0.45 };
  // 늘 같은 선명도라면(흐려도) 중앙값 이상이므로 찍는다.
  assert.equal(feed(initialState(), Array.from({ length: 30 }, () => blurry)).shots.length, 1);
  // 직전보다 흐린 프레임 하나는 중앙값에 못 미쳐 세기를 깬다: 촬영이 한 프레임분 뒤로 밀린다.
  const frames = Array.from({ length: 20 }, (_, i) => (i === 12 ? blurry : stable));
  const r = feed(initialState(), frames);
  assert.deepEqual(r.shots, [18]);
  assert.equal(r.hints[12], 'hold');
});

test('꼭짓점이 대각선의 1.5%를 넘게 움직이면 안정이 아니다', () => {
  const shifted = (k) => ({ quad: Q.map((n, i) => (i === 0 ? n + k : n)), motion: 0, sharp: 0.8 });
  // 두 자리를 0.02(한도 0.0212 이하)로 오가는 흔들림은 참는다.
  const small = Array.from({ length: 25 }, (_, i) => (i % 2 ? shifted(0.02) : stable));
  assert.equal(feed(initialState(), small).shots.length, 1);
  // 0.03(한도 초과)으로 오가면 찍지 않는다.
  const big = Array.from({ length: 25 }, (_, i) => (i % 2 ? shifted(0.03) : stable));
  const r = feed(initialState(), big);
  assert.deepEqual(r.shots, []);
  assert.ok(r.hints.every((h) => h === 'hold'), String(r.hints));
});

test('찍은 뒤 같은 자리의 안정 프레임으로는 다시 찍지 않는다', () => {
  let s = initialState();
  const first = feed(s, Array.from({ length: 30 }, () => stable));
  s = first.s;
  assert.equal(first.shots.length, 1);
  // 같은 윤곽이 3초 더 있어도 두 번 찍지 않는다(안내는 1.5초 뒤 조용해진다).
  const again = feed(s, Array.from({ length: 30 }, () => stable), 4000);
  assert.deepEqual(again.shots, []);
  assert.ok(again.hints.slice(16).every((h) => h === 'none'), String(again.hints));
});

test('윤곽이 사라졌다 다시 나타나면 다시 찍는다', () => {
  let s = initialState();
  s = feed(s, Array.from({ length: 30 }, () => stable)).s; // 1차 촬영
  s = feed(s, Array.from({ length: 5 }, () => none), 5000).s; // 사라짐
  const again = feed(s, Array.from({ length: 30 }, () => stable), 6000);
  assert.equal(again.shots.length, 1, JSON.stringify(again.shots));
});

test('꼭짓점이 대각선의 15%를 넘게 움직이면 다른 쪽으로 보고 다시 찍는다', () => {
  const moved = { quad: Q.map((n, i) => (i === 0 ? n + 0.25 : n)), motion: 0, sharp: 0.8 }; // 0.25 > 0.2121
  let s = initialState();
  s = feed(s, Array.from({ length: 30 }, () => stable)).s; // 1차 촬영
  const again = feed(s, Array.from({ length: 30 }, () => moved), 5000);
  assert.equal(again.shots.length, 1, JSON.stringify(again.shots));
  // 조금 움직인 것(0.1 < 0.2121)은 같은 쪽이다.
  s = again.s;
  const same = feed(s, Array.from({ length: 30 }, () => {
    const q = Q.map((n, i) => (i === 0 ? n + 0.1 : n));
    return { quad: q, motion: 0, sharp: 0.8 };
  }), 10000);
  assert.deepEqual(same.shots, []);
});

test('찍은 직후 1.5초 동안은 안내가 shot이고, 같은 자리에서는 조용해진다', () => {
  let s = initialState();
  const r = feed(s, Array.from({ length: 20 }, () => stable)); // t 1000..2900, 촬영은 그 사이
  s = r.s;
  const at = r.shots[0] * 100 + 1000; // 촬영 시각
  const just = step(s, stable, at + 1400);
  assert.equal(just.hint, 'shot');
  // 같은 자리에서 프레임이 계속 들어오면: 안내가 끝난 뒤 조용해지고(hint none), 다시 찍지 않는다.
  const later = feed(just.state, Array.from({ length: 12 }, () => stable), at + 1500);
  assert.equal(later.hints.at(-1), 'none', String(later.hints));
  assert.deepEqual(later.shots, []);
});

test('계약 밖의 quad는 윤곽 없는 것과 같다', () => {
  const bad = { quad: [0.1, NaN, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8], motion: 0, sharp: 0.8 };
  const r = feed(initialState(), Array.from({ length: 20 }, () => bad));
  assert.deepEqual(r.shots, []);
});

test('step은 들어온 상태를 바꾸지 않는다', () => {
  const s0 = initialState();
  const copy = JSON.parse(JSON.stringify(s0));
  const r = step(s0, stable, 1000);
  assert.deepEqual(s0, copy);
  assert.notEqual(r.state, s0);
});

test('applyShot은 셔터 순간의 윤곽을 막는다(대기 중 화면이 바뀌어도)', () => {
  // 1차 촬영까지 몰고 가서 발사 순간의 막음 윤곽을 구한다.
  let s = feed(initialState(), Array.from({ length: 30 }, () => stable)).s;
  const fire = s.shotQuad;
  assert.ok(fire, '발사 때 막음이 걸려야 한다');
  // 셔터 대기 중에 다음 쪽으로 넘어갔다고 치고(상태가 풀리고 새 창이 참) 정리한다.
  s = feed(s, Array.from({ length: 5 }, () => none), 5000).s;
  const moved = { quad: Q.map((n, i) => (i === 0 ? n + 0.25 : n)), motion: 0, sharp: 0.8 };
  const done = applyShot(s, fire, moved.quad, 6000);
  assert.deepEqual(done.shotQuad, fire);
  assert.equal(done.lostWhileShot, true); // 화면이 바뀌었으니 다음 안정 쪽이 찍힐 수 있다
  assert.deepEqual(done.win, []);
  // 새 쪽이 안정되면 다시 찍힌다.
  const again = feed(done, Array.from({ length: 30 }, () => moved), 7000);
  assert.equal(again.shots.length, 1, JSON.stringify(again.shots));
});

test('applyShot은 같은 쪽이면 막음을 유지한다', () => {
  let s = feed(initialState(), Array.from({ length: 30 }, () => stable)).s;
  const fire = s.shotQuad;
  const done = applyShot(s, fire, Q, 4000);
  assert.deepEqual(done.shotQuad, fire);
  assert.equal(done.lostWhileShot, false);
  const again = feed(done, Array.from({ length: 30 }, () => stable), 5000);
  assert.deepEqual(again.shots, []);
});

test('applyShot에 anchor를 안 주면(사진 가져오기) 막음은 그대로다', () => {
  let s = feed(initialState(), Array.from({ length: 30 }, () => stable)).s;
  const done = applyShot(s, undefined, null, 4000);
  assert.deepEqual(done.shotQuad, s.shotQuad);
  assert.equal(done.lastShotAt, 4000);
});
