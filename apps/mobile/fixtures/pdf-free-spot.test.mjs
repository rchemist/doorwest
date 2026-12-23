// PDF 서명·도장·사진 빈 곳에 놓기(pdf-free-spot.ts). 글자 줄 위에 얹히지 않게 민다.
// 사용: cd apps/mobile && node --test fixtures/pdf-free-spot.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { freeSpot } = await import(join(app, 'src/pdf-free-spot.ts'));

const A4 = { w: 595, h: 842 };
const line = (x, y, w, h = 11) => ({ x, y, w, h }); // y는 줄의 위
const sign = (x, y) => ({ x, y, w: 85, h: 30 });
const overlaps = (a, b) => a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y;

test('빈 곳을 누르면 누른 자리 그대로', () => {
  const out = freeSpot(sign(200, 400), [line(60, 100, 200)], A4);
  assert.deepEqual(out, { rect: sign(200, 400), moved: false });
});

test('날짜 줄 위를 누르면 옮긴 거리가 가장 짧은 빈 곳으로 간다', () => {
  // 신청서 아래쪽 "날짜 2026. 12. 18." 줄(560~571). 누른 자리(550~580)가 줄과 겹친다.
  // 위로 24pt(줄 위 여백 4 포함)가 아래로 25pt보다 가깝다.
  const date = line(70, 560, 200);
  const out = freeSpot(sign(100, 550), [date], A4);
  assert.equal(out.moved, true);
  assert.deepEqual(out.rect, { x: 100, y: 560 - 4 - 30, w: 85, h: 30 });
  assert.ok(!overlaps(out.rect, date));
});

test('줄 아래 쪽을 눌렀으면 아래 빈 곳으로 내려간다', () => {
  const date = line(70, 560, 200); // 560~571
  const out = freeSpot(sign(100, 565), [date], A4); // 565~595: 위로 39, 아래로 10
  assert.deepEqual(out.rect, { x: 100, y: 571 + 4, w: 85, h: 30 });
});

test('옆으로 비침이 더 가까우면 옆으로 민다', () => {
  // 줄(60~280) 오른쪽 끝을 걸쳐 눌렀다: 오른쪽으로 14pt 비키는 것이 위(24)·아래(25)보다 가깝다.
  const txt = line(60, 300, 220);
  const out = freeSpot({ x: 270, y: 290, w: 85, h: 30 }, [txt], A4);
  assert.equal(out.rect.x, 280 + 4);
  assert.equal(out.moved, true);
  assert.equal(out.rect.y, 290, '높이는 그대로');
  assert.equal(out.moved, true);
  assert.ok(!overlaps(out.rect, txt));
});

test('위로 비키는 것이 가까우면 위로', () => {
  const txt = line(60, 300, 300);
  // 누른 자리가 줄 아래 끝에 6pt만 걸친다 → 위로 10 내지 아래로 26: 위가 가깝다.
  const out = freeSpot({ x: 100, y: 294, w: 85, h: 30 }, [txt], A4);
  assert.ok(!overlaps(out.rect, txt));
  assert.ok(Math.abs(out.rect.y - (300 - 4 - 30)) < 0.01 || Math.abs(out.rect.y - 315) < 0.01, JSON.stringify(out.rect));
});

test('놓아 둔 서명·글상자도 피한다', () => {
  const placedSign = { x: 200, y: 400, w: 85, h: 30 };
  const out = freeSpot(sign(210, 410), [placedSign], A4);
  assert.equal(out.moved, true);
  assert.ok(!overlaps(out.rect, placedSign));
});

test('쪽 밖으로 나가지 않는다', () => {
  const blocks = [line(0, 812, 595)]; // 쪽 맨 아래 줄
  const out = freeSpot(sign(250, 805), blocks, A4);
  assert.ok(out.rect.y >= 0 && out.rect.y + out.rect.h <= 842 && out.rect.x >= 0 && out.rect.x + out.rect.w <= 595, JSON.stringify(out.rect));
  assert.ok(!overlaps(out.rect, blocks[0]));
});

test('누른 자리 근처(150pt)에 빈 곳이 없으면 마지막 글자 줄 아래로', () => {
  // 촘촘한 표: 누른 자리 사방이 막혀 있다.
  const blocks = [];
  for (let y = 40; y < 700; y += 16) for (let x = 20; x < 560; x += 100) blocks.push(line(x, y, 90, 12));
  const out = freeSpot(sign(250, 300), blocks, A4);
  assert.equal(out.moved, true);
  assert.equal(out.rect.y, 696 + 12 + 4); // 마지막 줄(696~708) 아래
  assert.equal(out.rect.x, 250);
  assert.ok(!blocks.some((b) => overlaps(out.rect, b)));
});

test('쪽이 꽉 차서 옮길 곳이 없으면 누른 자리를 쪽 안으로만 잘라 둔다', () => {
  const blocks = [line(0, 0, 595, 842)]; // 글자가 쪽 전체(스캔본의 긴 글자 조각)
  const out = freeSpot(sign(600, 830), blocks, A4);
  assert.deepEqual(out.rect, sign(510, 812));
  assert.ok(blocks.some((b) => overlaps(out.rect, b)));
});

test('놓아 둔 서명·날짜 줄·성명 줄 사이를 누르면 셋 다 피한다', () => {
  //    [ 날짜 줄 ]            y 300~311
  //    [ 놓아 둔 서명 ]        y 320~350
  //    [ 성명 줄 ]            y 360~371
  const date = line(60, 300, 400), sig = sign(100, 320), name = line(60, 360, 400);
  const out = freeSpot({ x: 80, y: 340, w: 85, h: 30 }, [date, name, sig], A4);
  assert.ok(out.moved && !overlaps(out.rect, date) && !overlaps(out.rect, name) && !overlaps(out.rect, sig), JSON.stringify(out.rect));
});
