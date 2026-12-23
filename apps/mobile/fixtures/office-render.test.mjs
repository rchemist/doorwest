// OFFICE-FIX(D1) 회귀 시험: XLSX 긴 정수 표시. (D2 PPTX 기하정보 없는 도형 글자는 crates/dw-pptx/tests/text_p3.rs `fixture_missing_geometry_deck`.)
// 합성 문서만 쓴다(저장소에 두지 않고 시험 안에서 만든다).
// 사용: cd apps/mobile && node --test fixtures/office-render.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('./ts-resolve.mjs', import.meta.url);

// 뷰어 모듈의 최상위 document/window 접근을 받는 최소 받침. 그리기는 하지 않는다.
const stubEl = () => ({ addEventListener: () => {}, removeEventListener: () => {}, style: {} });
globalThis.document = {
  addEventListener: () => {},
  removeEventListener: () => {},
  getElementById: () => stubEl(),
  createElement: () => ({ getContext: () => ({}), style: {} }),
};
globalThis.window = { addEventListener: () => {} };
globalThis.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };

const app = new URL('..', import.meta.url).href;
const { cellAt, cellText, rowHtml } = await import(`${app}src/office-xlsx.ts`);
const { piiXlsx } = await import('./ooxml-fixtures.mjs');
const { read } = await import('xlsx');

// ── D1: XLSX 긴 정수 ─────────────────────────────────────────────────────

test('D1: General 서식의 13자리 정수는 지수 표기 없이 풀로 보인다', () => {
  const wb = read(piiXlsx(), { type: 'buffer', dense: true, cellStyles: true, cellDates: true });
  const ws = wb.Sheets[wb.SheetNames[0]];
  assert.equal(cellText(cellAt(ws, 1, 0)), '9001011234568');
});

test('D1: 파일이 정한 표시 형식은 그대로 둔다', () => {
  assert.equal(cellText({ t: 'n', v: 9001011234568, w: '9,001,011,234,568', z: '#,##0' }), '9,001,011,234,568');
  assert.equal(cellText({ t: 'n', v: 1.5, w: '1.5', z: 'General' }), '1.5');
  assert.equal(cellText({ t: 'n', v: 12345678901234568, w: '1.23457E+16', z: 'General' }), '1.23457E+16');
  assert.equal(cellText({ t: 'n', v: -9001011234568, w: '-9.00101E+12', z: 'General' }), '-9001011234568');
  assert.equal(cellText({ t: 's', v: '900101-1234568', w: '900101-1234568', z: 'General' }), '900101-1234568');
});

test('D1: 숫자 칸은 넘치면 잘린 표시(…)가 난다', () => {
  const ws = { '!data': [[{ t: 'n', v: 9001011234568, w: '9.00101E+12', z: 'General' }]] };
  const s = { rows: [0], cols: [0], rowY: [22], rowH: [22], colX: [40], colW: [72], span: new Map(), skip: new Set(), ws };
  const html = rowHtml(s, 0);
  assert.match(html, /9001011234568/);
  assert.doesNotMatch(html, /E\+12/);
  assert.match(html, /text-overflow:ellipsis/);
});

test('D1: 글자 칸의 넘침(빈칸까지 보이기)은 그대로 둔다', () => {
  const ws = { '!data': [[{ t: 's', v: '긴 설명 글자', w: '긴 설명 글자' }, null]] };
  const s = { rows: [0], cols: [0, 1], rowY: [22], rowH: [22], colX: [40, 112], colW: [72, 72], span: new Map(), skip: new Set(), ws };
  const html = rowHtml(s, 0);
  assert.match(html, /class="spill"/);
  assert.doesNotMatch(html, /text-overflow:ellipsis/);
});
