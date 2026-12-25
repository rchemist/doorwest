// 여는 암호 창이 떠 있는 동안은 싣기가 시간으로 끝나지 않는다. vendor SDK의 실제 요청 타이머로 본다.
import assert from 'node:assert/strict';
import { mock, test } from 'node:test';

import { EditorTransport } from '../vendor/rhwp-editor/transport.js';
import { RhwpEditor } from '../vendor/rhwp-editor/index.js';
import { loadStudioFile } from '../src/hwp-sdk.ts';

globalThis.window = globalThis;

/** 답하지 않는 studio. `dialog.shown`이 암호 창이다. */
function open() {
  const dialog = { shown: false };
  const iframe = { contentDocument: { getElementById: (id) => (id === 'hwp-password-input' && dialog.shown ? {} : null) } };
  const transport = new EditorTransport(iframe, 'tauri://localhost/studio/index.html', {
    trustedAppOrigin: true,
    trustedNonce: '0123456789abcdef',
  });
  const sent = [];
  transport._port = { postMessage: (message) => sent.push(message), close: () => {} };
  const studio = new RhwpEditor(iframe, transport);
  Object.defineProperty(studio, 'element', { value: iframe });
  const load = loadStudioFile(studio, new Uint8Array([1]), 'a.hwp');
  const state = { done: null };
  load.then(
    () => (state.done = 'loaded'),
    (error) => (state.done = error.message),
  );
  const answer = () =>
    transport._handlePortMessage({
      type: 'rhwp-response',
      version: 1,
      sessionId: sent[0].sessionId,
      id: sent[0].id,
      result: { pageCount: 1 },
    });
  return { dialog, transport, state, answer };
}

async function pass(seconds) {
  for (let i = 0; i < seconds; i += 1) mock.timers.tick(1000);
  await new Promise((resolve) => setImmediate(resolve));
}

test.beforeEach(() => mock.timers.enable({ apis: ['setTimeout', 'setInterval'] }));
test.afterEach(() => mock.timers.reset());

test('the password dialog may stay open as long as the person likes', async () => {
  const { dialog, state, answer } = open();
  await pass(5);
  dialog.shown = true;
  await pass(600);
  assert.equal(state.done, null);
  dialog.shown = false;
  await pass(50);
  answer();
  await pass(1);
  assert.equal(state.done, 'loaded');
});

test('a load that never reaches the dialog still ends', async () => {
  const { state } = open();
  await pass(59);
  assert.equal(state.done, null);
  await pass(2);
  assert.equal(state.done, 'Request timeout: loadFile');
});

test('a load stuck after the dialog was answered still ends', async () => {
  const { dialog, state } = open();
  dialog.shown = true;
  await pass(120);
  dialog.shown = false;
  await pass(61);
  assert.equal(state.done, 'Request timeout: loadFile');
});

test('only this request is given longer', () => {
  const { transport } = open();
  assert.equal(transport._requestTimeoutMs, undefined);
});
