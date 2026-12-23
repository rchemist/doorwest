// AI 요약 저장(ai-summary-store.ts) 시험: 문서별 최근 요약을 기기에만 둔다.
// 사용: cd apps/mobile && node --test fixtures/ai-summary-store.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const mem = new Map();
globalThis.localStorage = {
  getItem: (k) => (mem.has(k) ? mem.get(k) : null),
  setItem: (k, v) => { mem.set(k, String(v)); },
  removeItem: (k) => { mem.delete(k); },
};

const M = await import(join(dirname(fileURLToPath(import.meta.url)), '..', 'src', 'ai-summary-store.ts'));
const rec = (i) => ({ text: `요약 ${i}`, provider: 'openai', model: 'mock', savedAt: 1000 + i });

test('기억한 요약을 도로 읽는다', () => {
  M.saveSummary('d1', rec(1));
  assert.deepEqual(M.getSummary('d1'), rec(1));
});

test('없는 문서는 null이다', () => {
  assert.equal(M.getSummary('nope'), null);
});

test('같은 문서에 다시 저장하면 갈아 끼운다', () => {
  M.saveSummary('d1', rec(1));
  M.saveSummary('d1', rec(2));
  assert.equal(M.getSummary('d1').text, '요약 2');
});

test('100개를 넘으면 가장 오래된 문서부터 버린다', () => {
  mem.clear();
  for (let i = 0; i < 101; i++) M.saveSummary(`d${i}`, rec(i));
  assert.equal(M.getSummary('d0'), null);
  assert.equal(M.getSummary('d1').text, '요약 1');
  assert.equal(M.getSummary('d100').text, '요약 100');
});

test('지운 문서의 요약은 치운다', () => {
  mem.clear();
  M.saveSummary('d1', rec(1));
  M.clearSummary('d1');
  assert.equal(M.getSummary('d1'), null);
});

test('keepSummaries는 살아 있는 문서만 남긴다', () => {
  const all = { a: rec(1), b: rec(2), c: rec(3) };
  assert.deepEqual(Object.keys(M.keepSummaries(all, ['a', 'c'])).sort(), ['a', 'c']);
});

test('capSummaries는 상한만큼 최신을 남긴다', () => {
  const all = { a: rec(1), b: rec(2), c: rec(3) };
  assert.deepEqual(Object.keys(M.capSummaries(all, 2)).sort(), ['b', 'c']);
});
