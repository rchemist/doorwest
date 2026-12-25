import assert from 'node:assert/strict';
import { test } from 'node:test';

const { importLegacy, legacyDrafts, quietStudioAutosave, readLegacyRows } = await import('../src/draft-legacy.ts');

const bytes = new Uint8Array([1, 2, 3]).buffer;

test('protected and empty rows stay where they are; names become .hwp', () => {
  const out = legacyDrafts([
    { id: 'a', fileName: '보고.hwpx', savedAt: 5, data: bytes },
    { id: 'b', fileName: 'x.hwp', savedAt: 6, data: bytes, protection: { version: 1 } },
    { id: 'c', fileName: 'y.hwp', savedAt: 7, data: new ArrayBuffer(0) },
  ]);
  assert.deepEqual(out.map((d) => [d.row, d.name, d.savedAt, d.data.length]), [['a', '보고.hwp', 5, 3]]);
  assert.match(out[0].id, /^[0-9a-f]{16}$/);
  assert.equal(legacyDrafts([{ id: 'a', fileName: 'a.hwp', savedAt: 1, data: bytes }])[0].id, out[0].id);
});

test('turns off both studio autosaves and keeps the other settings', () => {
  const held = new Map([['rhwp-settings', JSON.stringify({ theme: { mode: 'dark' }, autosave: { idleDelaySeconds: 30 } })]]);
  quietStudioAutosave({ getItem: (k) => held.get(k) ?? null, setItem: (k, v) => void held.set(k, v) });
  assert.deepEqual(JSON.parse(held.get('rhwp-settings')), {
    theme: { mode: 'dark' },
    autosave: { idleDelaySeconds: 30, recoveryEnabled: false, idleSaveEnabled: false },
  });
});

test('one row that fails does not stop the others', async () => {
  const rows = ['a', 'b', 'c'].map((id) => ({ id, fileName: `${id}.hwp`, savedAt: 1, data: bytes }));
  const put = [];
  const all = await importLegacy(rows, async (d) => {
    if (d.row === 'b') throw new Error('full');
    put.push(d.row);
  });
  assert.equal(all, false);
  assert.deepEqual(put, ['a', 'c']);
  assert.equal(await importLegacy(rows, async () => {}), true);
});

/** open()이 그 순서로 사건을 내는 IndexedDB. */
function failingIndexedDb(isNew) {
  globalThis.indexedDB = {
    open() {
      const request = { transaction: { abort() {} }, error: new Error('UnknownError') };
      queueMicrotask(() => {
        if (isNew) request.onupgradeneeded();
        request.onerror({ preventDefault() {} });
      });
      return request;
    },
  };
}

test('only our own abort means there is no old store; other open errors reject', async () => {
  try {
    failingIndexedDb(true);
    assert.deepEqual(await readLegacyRows(), []);
    failingIndexedDb(false);
    await assert.rejects(readLegacyRows(), /UnknownError/);
  } finally {
    delete globalThis.indexedDB;
  }
});
