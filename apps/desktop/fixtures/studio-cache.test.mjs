// 옛 studio의 service worker·캐시 지우기: 지울 것만 지우고, 오래 걸리거나 실패해도 편집기는 뜬다.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const { clearStudioCache, clearWithin } = await import('../src/studio-cache.ts');

function stores({ workers = 0, caches = [] } = {}) {
  const done = { unregistered: 0, deleted: [] };
  return {
    done,
    workers: {
      getRegistrations: async () =>
        Array.from({ length: workers }, () => ({ unregister: async () => void (done.unregistered += 1) })),
    },
    caches: { keys: async () => caches, delete: async (name) => done.deleted.push(name) },
  };
}

test('every registration and cache of the origin is removed and logged', async () => {
  const s = stores({ workers: 1, caches: ['workbox-precache', 'wasm-cache'] });
  const logs = [];
  await clearWithin(s, (m) => logs.push(m));
  assert.equal(s.done.unregistered, 1);
  assert.deepEqual(s.done.deleted, ['workbox-precache', 'wasm-cache']);
  assert.match(logs[0], /^studio_cache_cleared workers=1 caches=2 /);
});

test('nothing to remove, or no storage at all, is silent', async () => {
  const logs = [];
  await clearWithin(stores(), (m) => logs.push(m));
  assert.deepEqual(await clearStudioCache({}), { workers: 0, caches: 0 });
  assert.deepEqual(logs, []);
});

test('a failure or a hang is logged and does not block start-up', async () => {
  const logs = [];
  await clearWithin({ caches: { keys: () => Promise.reject(new Error('denied')) } }, (m) => logs.push(m));
  await clearWithin({ workers: { getRegistrations: () => new Promise(() => {}) } }, (m) => logs.push(m), 20);
  assert.deepEqual(logs, ['studio_cache_clear_failed Error: denied', 'studio_cache_clear_timeout ms=20']);
});
