// 편집기 iframe의 execCommand('paste')는 앱의 네이티브 붙이기로 간다.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { routePaste } from '../src/paste-route.ts';

function fakeDoc() {
  const calls = [];
  return { calls, execCommand: (...args) => (calls.push(args), false) };
}

test('paste goes to the native paste, not to the document', () => {
  const doc = fakeDoc();
  let pasted = 0;
  routePaste(doc, () => pasted++);
  assert.equal(doc.execCommand('paste'), true);
  assert.equal(pasted, 1);
  assert.deepEqual(doc.calls, []);
});

test('other commands reach the document unchanged', () => {
  const doc = fakeDoc();
  let pasted = 0;
  routePaste(doc, () => pasted++);
  assert.equal(doc.execCommand('insertText', false, 'a'), false);
  assert.equal(pasted, 0);
  assert.deepEqual(doc.calls, [['insertText', false, 'a']]);
});

test('routing the same document twice still pastes once', () => {
  const doc = fakeDoc();
  let pasted = 0;
  routePaste(doc, () => pasted++);
  routePaste(doc, () => pasted++);
  doc.execCommand('paste');
  assert.equal(pasted, 1);
});
