// 바깥 앱으로 열기(external.ts) 중 순수 부분(canOpenExternal)의 시험.
// 실제 열기(openExternal)는 Tauri 플러그인이 필요해 기기에서 확인한다.
// 사용: cd apps/mobile && node --test fixtures/external.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { canOpenExternal } from '../src/external.ts';

test('https와 mailto만 바깥으로 연다', () => {
  assert.equal(canOpenExternal('https://rchemist.io'), true);
  assert.equal(canOpenExternal('mailto:service@rchemist.io?subject=a&body=b'), true);
});

test('그 밖의 scheme·상대 주소는 막는다', () => {
  for (const u of [
    'http://rchemist.io',
    'tauri://localhost/',
    'file:///tmp/a.pdf',
    'javascript:alert(1)',
    'data:text/html,hi',
    '/about',
    'rchemist.io',
    '',
    'https:broken url',
  ]) assert.equal(canOpenExternal(u), false, u);
});
