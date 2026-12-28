// 암호를 기다리는 문서가 있어도 에이전트가 문서 목록을 받는다. 깨지면 목록 요청 전체가 오류로 돌아간다.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import ts from 'typescript';

registerHooks({
  resolve(specifier, context, next) {
    // 번들러가 주소나 본문으로 바꾸는 자산. 이 시험은 쓰지 않는다.
    if (/\?|\.css$/.test(specifier)) return { url: 'data:text/javascript,export default ""', shortCircuit: true };
    if (/^\.\.?\//.test(specifier) && !/\.(ts|mjs|js|json)$/.test(specifier)) {
      const url = new URL(`${specifier}.ts`, context.parentURL);
      if (existsSync(fileURLToPath(url))) return { url: url.href, shortCircuit: true };
    }
    return next(specifier, context);
  },
  // Node의 타입 지우기는 생성자 매개변수 속성을 받지 않는다.
  load(url, context, next) {
    if (!/\/src\/.*\.ts$/.test(url)) return next(url, context);
    const { outputText } = ts.transpileModule(readFileSync(fileURLToPath(url), 'utf8'), {
      compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ESNext },
    });
    return { format: 'module', source: outputText, shortCircuit: true };
  },
});

const element = () => ({ style: {}, classList: { add() {} }, append() {}, addEventListener() {}, setAttribute() {} });
globalThis.window = globalThis;
globalThis.document = { createElement: element, addEventListener() {}, body: element() };

const callbacks = new Map();
const events = new Map();
let reply;
globalThis.__TAURI_INTERNALS__ = {
  transformCallback(callback) {
    callbacks.set(callbacks.size + 1, callback);
    return callbacks.size;
  },
  async invoke(command, args) {
    if (command === 'plugin:event|listen') events.set(args.event, callbacks.get(args.handler));
    if (command === 'mcp_reply') reply(args.result);
    return true;
  },
};

const { HwpEditor } = await import('../src/hwp-editor.ts');
const { startMcpBridge } = await import('../src/mcp-bridge.ts');

/** 문서가 실리기 전에는 상태를 묻는 요청을 거절하는 studio. */
function studio(load) {
  let loaded = false;
  return {
    element: null,
    onPageChanged() {},
    onHostShortcut() {},
    onContentChanged() {},
    loadFile: () => load.then(() => (loaded = true)),
    getSaveProtectionState: async () => ({ requiresPasswordForSave: false }),
    getDocumentState: async () => {
      if (!loaded) throw new Error('not loaded');
      return { dirty: true };
    },
  };
}

test('a document waiting for its password does not hide the others from the agent', async () => {
  let unlock;
  const waiting = new HwpEditor();
  waiting.boot = async () => studio(new Promise((resolve) => (unlock = resolve)));
  const open = new HwpEditor();
  open.boot = async () => studio(Promise.resolve());
  await open.load(new Uint8Array([1]), 'open.hwp');
  const loading = waiting.load(new Uint8Array([1]), 'locked.hwp');
  const tabs = [['a', waiting], ['b', open]].map(([docId, editor]) => ({
    docId,
    editor,
    record: { name: `${docId}.hwp`, kind: 'hwp', path: '' },
  }));
  await startMcpBridge({ tabs: { list: () => tabs, active: () => tabs[1] } });
  const list = async () => {
    const result = await new Promise((resolve) => {
      reply = resolve;
      events.get('mcp-call')({ payload: { callId: 1, name: 'open_documents', args: { action: 'list' } } });
    });
    assert.ok(!result.isError, result.content[0].text);
    return JSON.parse(result.content[0].text).documents.map((d) => [d.docId, d.dirty, d.opening ?? false]);
  };

  assert.deepEqual(await list(), [['a', false, true], ['b', true, false]]);

  unlock();
  await loading;
  assert.deepEqual(await list(), [['a', true, false], ['b', true, false]]);
});
