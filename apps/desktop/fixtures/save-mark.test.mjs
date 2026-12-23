// 저장 뒤 바뀜 표시: 쓰는 동안 고친 것이 있으면 내리지 않는다.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const { settleSaved } = await import('../src/save-mark.ts');

async function run(exported, revisions) {
  let notified = false;
  const outcome = await settleSaved({
    exported,
    revision: async () => revisions.shift(),
    notify: async () => void (notified = true),
  });
  return { outcome, notified };
}

test('no edit since the bytes were taken clears the mark', async () => {
  assert.deepEqual(await run(4, [4, 4]), { outcome: 'clean', notified: true });
});

test('an edit made while writing keeps the mark and studio is not told', async () => {
  assert.deepEqual(await run(4, [5]), { outcome: 'edited', notified: false });
});

test('an edit made while studio is being told is still kept', async () => {
  assert.deepEqual(await run(4, [4, 5]), { outcome: 'edited-late', notified: true });
});

test('an unreadable revision behaves as before', async () => {
  assert.equal((await run(null, [])).outcome, 'clean');
  assert.equal((await run(4, [null, null])).outcome, 'clean');
});
