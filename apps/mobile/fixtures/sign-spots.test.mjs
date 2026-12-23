// "(인)·(서명)" 자리 글자 규칙(sign-spots-text.ts) 시험. 화면·실제 놓기는 headless E2E가 본다.
// 사용: cd apps/mobile && node --test fixtures/sign-spots.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { findSpotRanges, hwpSignQueries, placeX, spotCenter, spotsInPieces, stampMmFor } = await import(join(app, 'src/sign-spots-text.ts'));
const cut = (t) => findSpotRanges(t).map((r) => t.slice(r.start, r.end));

test('괄호 표지와 서명 라벨을 찾는다', () => {
  assert.deepEqual(cut('보호자 김도어 (인)'), ['(인)']);
  assert.deepEqual(cut('신청인 (서명 또는 인)'), ['(서명 또는 인)']);
  assert.deepEqual(cut('성명 ( 서명 ) 날짜'), ['( 서명 )']);
  assert.deepEqual(cut('대표 홍길동 (印)'), ['(印)']);
  assert.deepEqual(cut('서명: ________'), ['서명:']);
  assert.deepEqual(cut('서명 ： '), ['서명 ：']);
  assert.deepEqual(cut('（인）'), ['（인）']);
});

test('긴 표지가 짧은 표지를 삼킨다(겹침 없음)', () => {
  const r = findSpotRanges('(서명 또는 인)');
  assert.equal(r.length, 1);
});

test('다국어 괄호·라벨 표지를 찾는다', () => {
  assert.deepEqual(cut('Signature: ____'), ['Signature:']);
  assert.deepEqual(cut('Parent Signature :'), ['Signature :']);
  assert.deepEqual(cut('Signature of Parent/Guardian:'), ['Signature of Parent/Guardian:']);
  assert.deepEqual(cut('(signature)'), ['(signature)']);
  assert.deepEqual(cut('Unterschrift:'), ['Unterschrift:']);
  assert.deepEqual(cut('Datum, Unterschrift:'), ['Unterschrift:']);
  assert.deepEqual(cut('Firma del solicitante:'), ['Firma del solicitante:']);
  assert.deepEqual(cut('(Firma)'), ['(Firma)']);
  assert.deepEqual(cut('Signature :'), ['Signature :']);
  assert.deepEqual(cut('Assinatura do responsável:'), ['Assinatura do responsável:']);
  assert.deepEqual(cut('署名：'), ['署名：']);
  assert.deepEqual(cut('（署名）'), ['（署名）']);
  assert.deepEqual(cut('氏名 ㊞'), ['㊞']);
  assert.deepEqual(cut('(捺印)'), ['(捺印)']);
  assert.deepEqual(cut('签名：'), ['签名：']);
  assert.deepEqual(cut('簽名:'), ['簽名:']);
  assert.deepEqual(cut('（盖章）'), ['（盖章）']);
  assert.deepEqual(cut('(签名盖章)'), ['(签名盖章)']);
  assert.deepEqual(cut('Chữ ký:'), ['Chữ ký:']);
  assert.deepEqual(cut('(Ký, ghi rõ họ tên)'), ['(Ký, ghi rõ họ tên)']);
  assert.deepEqual(cut('(Ký tên)'), ['(Ký tên)']);
});

test('다국어 비슷해도 자리가 아니면 잡지 않는다', () => {
  assert.deepEqual(cut('Design: modern'), []);
  assert.deepEqual(cut('Assignment:'), []);
  assert.deepEqual(cut('signature verification is required'), []);
  assert.deepEqual(cut('Signed copies are kept'), []);
  assert.deepEqual(cut('(signed by the school)'), []);
  assert.deepEqual(cut('Kýhiệu:'), []);
});

test('HWP 질의는 같은 표에서 만들고 기존 한국어를 모두 포함한다', () => {
  const qs = hwpSignQueries();
  const set = new Set(qs.map(([q]) => q));
  for (const q of ['(인)', '(印)', '(서명)', '(날인)', '(서명 또는 인)', '(서명 또는 날인)', '(서명/인)', '（인）', '（서명）', '서명:', '서명 :', '서명：']) assert.ok(set.has(q), q);
  for (const q of ['Signature:', '(署名)', '签名：', '(Ký, ghi rõ họ tên)']) assert.ok(set.has(q), q);
  const byQ = new Map(qs);
  assert.equal(byQ.get('Signature:'), true);
  assert.equal(byQ.get('(署名)'), false);
  // 정규식 꼴 라벨·괄호 안 지시문은 엔진 질의에 없다
  for (const [q] of qs) assert.ok(!q.includes('[^'), q);
});

test('조각에서 다국어 라벨 자리도 글자 뒤로 잡는다', () => {
  const s = spotsInPieces(0, [{ str: 'Signature: ', left: 0, right: 110, y: 300, h: 10 }]);
  assert.equal(s.length, 1);
  assert.ok(s[0].cx > s[0].x + s[0].w);
});

test('일반 글에는 반응하지 않는다', () => {
  assert.deepEqual(cut('인감 증명 및 서명 확인 사항, 인정'), []);
  assert.deepEqual(cut('이름(인수자)와 (인원)'), []);
});

test('라벨은 글자 뒤 빈 곳, 괄호는 글자 가운데에 놓는다', () => {
  const r = { x: 100, y: 200, w: 30, h: 10 };
  assert.deepEqual(spotCenter(r, false), { cx: 115, cy: 205 });
  const l = spotCenter(r, true);
  assert.ok(l.cx > r.x + r.w && l.cy === 205 && l.lead);
  // 라벨 자리에 폭 80짜리 서명을 놓으면 왼쪽 끝이 라벨 뒤라 라벨 글자를 덮지 않는다.
  assert.ok(placeX(l, 80) - 40 > r.x + r.w);
  assert.equal(placeX(spotCenter(r, false), 80), 115);
});

test('PDF 글자 조각 안의 위치를 글자 폭으로 가늠한다', () => {
  // 10글자 조각(폭 100), 끝 3글자가 (인)
  const s = spotsInPieces(2, [{ str: '보호자 김도어(인)', left: 50, right: 50 + 10 * 10, y: 300, h: 10 }]);
  assert.equal(s.length, 1);
  assert.equal(s[0].page, 2);
  assert.ok(Math.abs(s[0].x - (50 + 7 * 10)) < 1e-9 && Math.abs(s[0].w - 30) < 1e-9);
  assert.equal(s[0].y, 290);
});

test('도장 크기는 글자 높이의 2.2배', () => {
  assert.equal(stampMmFor(12), 7); // 12px*2.2=26.4px ≈ 7.0mm
});
