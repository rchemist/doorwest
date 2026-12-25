// 받은 원본의 암호가 빠진 문서에 다시 걸기를 권하는 띠. 판정 자체는 Rust(store/locked.rs)가 시험한다.
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

registerHooks({
  resolve(specifier, context, next) {
    if (/^\.\.?\//.test(specifier) && !/\.(ts|mjs|js|json)$/.test(specifier)) {
      const url = new URL(`${specifier}.ts`, context.parentURL);
      if (existsSync(fileURLToPath(url))) return { url: url.href, shortCircuit: true };
    }
    return next(specifier, context);
  },
});

/** 띠와 암호 창이 쓰는 만큼의 DOM. */
class Node {
  children = [];
  listeners = {};
  value = '';
  textContent = '';
  className = '';
  parent = null;
  constructor(tag) {
    this.tag = tag;
  }
  append(...nodes) {
    for (const node of nodes) {
      if (typeof node === 'string') continue;
      node.parent = this;
      this.children.push(node);
    }
  }
  prepend(node) {
    node.parent = this;
    this.children.unshift(node);
  }
  remove() {
    if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this);
    this.parent = null;
  }
  setAttribute() {}
  focus() {}
  addEventListener(name, listener) {
    this.listeners[name] = listener;
  }
  fire(name) {
    this.listeners[name]?.({ preventDefault() {} });
  }
  all(tag) {
    return this.children.flatMap((c) => [...(c.tag === tag ? [c] : []), ...(c.all?.(tag) ?? [])]);
  }
}

const calls = [];
let offer = true;
globalThis.window = globalThis;
globalThis.window.__TAURI_INTERNALS__ = {
  invoke: async (command, args) => {
    calls.push([command, args]);
    return command === 'doc_relock_offer' ? offer : undefined;
  },
};
globalThis.document = {
  body: new Node('body'),
  createElement: (tag) => new Node(tag),
  addEventListener: () => {},
  removeEventListener: () => {},
};
globalThis.requestAnimationFrame = (run) => setImmediate(run);

const { offerRelock } = await import('../src/relock-banner.ts');
const { HwpEditor } = await import('../src/hwp-editor.ts');

const settle = () => new Promise((resolve) => setTimeout(resolve, 5));

async function show({ sealed = false, saved = true } = {}) {
  calls.length = 0;
  document.body.children = [];
  const log = [];
  const editor = {
    container: new Node('div'),
    sealed,
    loadFailed: false,
    protect: (password) => log.push(['protect', password]),
  };
  await offerRelock(
    editor,
    () => ({ id: 'd1', name: 'a.hwp' }),
    async () => (log.push(['save']), saved),
  );
  const bar = () => editor.container.children[0];
  const [lock, close] = bar()?.all('button') ?? [];
  const dialog = () => document.body.children[0];
  const type = (first, second) => {
    const inputs = dialog().all('input');
    [inputs[0].value, inputs[1].value] = [first, second];
    dialog().all('form')[0].fire('submit');
  };
  return { log, bar, lock, close, dialog, type };
}

const commands = () => calls.map(([command]) => command);

test('the banner shows only when the original was locked and this tab is not', async () => {
  offer = true;
  assert.ok((await show()).bar());
  offer = false;
  assert.equal((await show()).bar(), undefined);
  offer = true;
  assert.equal((await show({ sealed: true })).bar(), undefined);
  assert.deepEqual(commands(), []);
});

test('closing it is remembered for the document', async () => {
  const { bar, close } = await show();
  close.fire('click');
  assert.equal(bar(), undefined);
  assert.deepEqual(calls.at(-1), ['doc_relock_dismiss', { id: 'd1' }]);
});

test('locking asks twice for five characters, offers no plain save, protects and saves', async () => {
  const { log, bar, lock, dialog, type } = await show();
  lock.fire('click');
  assert.equal(dialog().all('button').length, 2, 'save and cancel only');
  type('abcd', 'abcd');
  type('abcde', 'abcdf');
  await settle();
  assert.deepEqual(log, []);
  type('abcde', 'abcde');
  await settle();
  assert.deepEqual(log, [['protect', 'abcde'], ['save']]);
  assert.equal(bar(), undefined);
  assert.equal(commands().at(-1), 'doc_relock_dismiss');
  assert.ok(!JSON.stringify(calls).includes('abcde'), 'the password goes to no command');
});

test('cancelling the password keeps the banner and writes nothing', async () => {
  const { log, bar, lock, dialog } = await show();
  lock.fire('click');
  dialog().all('button').at(-1).fire('click');
  await settle();
  assert.deepEqual(log, []);
  assert.ok(bar());
  assert.deepEqual(commands(), ['doc_relock_offer']);
});

test('a failed save keeps the banner', async () => {
  const { bar, lock, type } = await show({ saved: false });
  lock.fire('click');
  type('abcde', 'abcde');
  await settle();
  assert.ok(bar());
  assert.equal(lock.disabled, false);
  assert.deepEqual(commands(), ['doc_relock_offer']);
});

test('a tab marked protected saves locked and counts as unsaved until then', async () => {
  const asked = [];
  const editor = new HwpEditor();
  editor.studio = {
    getSaveProtectionState: async () => ({ requiresPasswordForSave: false, documentEpoch: 1, changeSeq: 0 }),
    getSelectionContext: async () => ({ changeSeq: 0 }),
    exportPasswordProtectedDocument: async (request) => (asked.push(request.password), { bytes: new Uint8Array([1]) }),
  };
  editor.protect('abcde');
  assert.equal(editor.sealed, true);
  assert.equal(editor.isDirty(), true);
  await editor.exportBytes();
  assert.deepEqual(asked, ['abcde']);
});
