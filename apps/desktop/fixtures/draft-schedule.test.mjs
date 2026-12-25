import assert from 'node:assert/strict';
import { test } from 'node:test';

import { DraftSchedule } from '../src/draft-schedule.ts';

function rig() {
  const log = [];
  const clock = { now: 1_000_000 };
  let ids = 0;
  const host = {
    now: () => clock.now,
    newId: () => `id${++ids}`,
    write: async (id, key, bytes) => {
      if (key.writeGate) await key.writeGate;
      if (key.writeError) throw key.writeError;
      log.push(`write ${id} ${key.name} ${new TextDecoder().decode(bytes)}`);
    },
    remove: async (id) => void log.push(`remove ${id}`),
    release: async (id) => void log.push(`release ${id}`),
    failed: (e) => void log.push(`failed ${e}`),
  };
  const schedule = new DraftSchedule(host);
  return { log, clock, schedule };
}

function doc(name, clock) {
  const d = {
    name,
    n: 0,
    dirty: false,
    composing: false,
    gone: false,
    protectedDoc: false,
    takeMs: 0,
    gate: null,
    edit() {
      d.n += 1;
      d.dirty = true;
    },
    isDirty: () => d.dirty,
    seq: () => String(d.n),
    busy: () => d.composing,
    lost: () => d.gone,
    take: async () => {
      const n = d.n;
      if (d.gate) await d.gate;
      clock.now += d.takeMs;
      return d.protectedDoc ? null : new TextEncoder().encode(`v${n}`);
    },
  };
  return d;
}

/** 1초마다 tick. */
async function run(r, docs, seconds, each) {
  for (let i = 0; i < seconds; i += 1) {
    each?.(i);
    await r.schedule.tick(docs);
    r.clock.now += 1000;
  }
}

test('drafts 5 s after the last edit, once', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  await run(r, [a], 5);
  assert.deepEqual(r.log, []);
  await run(r, [a], 10);
  assert.deepEqual(r.log, ['write id1 a v1']);
});

test('continuous editing is drafted by 60 s', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  await run(r, [a], 60, () => a.edit());
  assert.deepEqual(r.log, []);
  await run(r, [a], 2, () => a.edit());
  assert.equal(r.log.length, 1);
});

test('nothing is taken while composing or for a clean document', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  const b = doc('b', r.clock);
  a.edit();
  a.composing = true;
  await run(r, [a, b], 50);
  assert.deepEqual(r.log, []);
  a.composing = false;
  await run(r, [a, b], 1);
  assert.deepEqual(r.log, ['write id1 a v1']);
});

test('one draft at a time across tabs', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  const b = doc('b', r.clock);
  a.edit();
  b.edit();
  let open;
  a.gate = new Promise((resolve) => (open = resolve));
  await run(r, [a, b], 5);
  const first = r.schedule.tick([a, b]);
  r.clock.now += 1000;
  await r.schedule.tick([a, b]);
  assert.deepEqual(r.log, []);
  open();
  await first;
  await run(r, [a, b], 1);
  assert.deepEqual(r.log, ['write id1 a v1', 'write id2 b v1']);
});

test('the next draft waits 20 times the last export', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.takeMs = 1000;
  a.edit();
  await run(r, [a], 6);
  assert.equal(r.log.length, 1);
  a.edit();
  await run(r, [a], 18);
  assert.equal(r.log.length, 1);
  await run(r, [a], 4);
  assert.equal(r.log.length, 2);
});

test('saved and clean removes the draft; an edit during the save keeps it', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  await run(r, [a], 7);
  let done = await r.schedule.saving(a);
  a.edit();
  await run(r, [a], 90);
  assert.deepEqual(r.log, ['write id1 a v1'], '저장 중에는 뜨지 않는다');
  await done(true);
  assert.equal(r.schedule.latest(a), null, '저장 전에 뜬 것은 되살릴 것으로 치지 않는다');
  await run(r, [a], 7);
  assert.deepEqual(r.log.at(-1), 'write id1 a v2');
  done = await r.schedule.saving(a);
  a.dirty = false;
  await done(true);
  assert.deepEqual(r.log.at(-1), 'remove id1');
});

test('a failed save keeps the draft', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  await run(r, [a], 7);
  const done = await r.schedule.saving(a);
  await done(false);
  assert.deepEqual(r.log, ['write id1 a v1']);
  assert.ok(r.schedule.latest(a));
});

test('a save waits for the draft being taken', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  let open;
  a.gate = new Promise((resolve) => (open = resolve));
  await run(r, [a], 5);
  const taking = r.schedule.tick([a]);
  let started = false;
  const saving = r.schedule.saving(a).then((done) => ((started = true), done));
  await Promise.resolve();
  assert.equal(started, false);
  open();
  await taking;
  await saving;
  assert.equal(started, true);
});

test('discard during a write does not bring the draft back', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  let open;
  a.gate = new Promise((resolve) => (open = resolve));
  await run(r, [a], 5);
  const taking = r.schedule.tick([a]);
  const closing = r.schedule.close(a);
  open();
  await Promise.all([taking, closing]);
  assert.deepEqual(r.log, []);
});

test('closing while the first draft is being written removes it before returning', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  let open;
  a.writeGate = new Promise((resolve) => (open = resolve));
  await run(r, [a], 5);
  const taking = r.schedule.tick([a]);
  await new Promise((resolve) => setImmediate(resolve));
  const closing = r.schedule.close(a).then(() => r.log.push('closed'));
  open();
  await Promise.all([taking, closing]);
  assert.deepEqual(r.log, ['write id1 a v1', 'remove id1', 'closed']);
});

test('closing a tab removes its draft, a stopped engine keeps it', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  const b = doc('b', r.clock);
  a.edit();
  b.edit();
  await run(r, [a, b], 8);
  await r.schedule.close(a);
  assert.equal(r.log.at(-1), 'remove id1');
  // 엔진이 멈추면 바뀜이 없다고 알린다.
  b.gone = true;
  b.dirty = false;
  await run(r, [b], 3);
  assert.equal(r.log.at(-1), 'remove id1');
  assert.ok(r.schedule.latest(b));
  await r.schedule.close(b);
  assert.equal(r.log.at(-1), 'release id2');
});

test('a document that turns clean without a save loses its draft', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  await run(r, [a], 7);
  a.dirty = false;
  await run(r, [a], 1);
  assert.equal(r.log.at(-1), 'remove id1');
});

test('a protected document is never written and an earlier draft goes', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  await run(r, [a], 7);
  a.protectedDoc = true;
  a.edit();
  await run(r, [a], 20);
  assert.deepEqual(r.log, ['write id1 a v1', 'remove id1']);
});

test('a failed write is reported and retried later', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.writeError = 'disk_full';
  a.edit();
  await run(r, [a], 20);
  assert.deepEqual(r.log, ['failed disk_full']);
  a.writeError = null;
  await run(r, [a], 30);
  assert.equal(r.log.at(-1), 'write id1 a v1');
});

test('a restored tab takes over the leftover draft', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.dirty = true;
  r.schedule.adopt(a, 'old', 5);
  await run(r, [a], 90);
  assert.deepEqual(r.log, []);
  a.edit();
  await run(r, [a], 7);
  assert.deepEqual(r.log, ['write old a v1']);
});

test('a busy flag that never clears is ignored after one max wait', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  a.composing = true;
  await run(r, [a], 60);
  assert.deepEqual(r.log, []);
  await run(r, [a], 2);
  assert.deepEqual(r.log, ['write id1 a v1']);
});

test('a kept draft is never removed by the tab again', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  await run(r, [a], 7);
  await r.schedule.keep(a);
  a.dirty = false;
  await run(r, [a], 3);
  await r.schedule.close(a);
  assert.deepEqual(r.log, ['write id1 a v1', 'release id1']);
});

test('recovering during the first write waits for it, and does not wait for ever', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  let open;
  a.writeGate = new Promise((resolve) => (open = resolve));
  await run(r, [a], 5);
  const taking = r.schedule.tick([a]);
  await new Promise((resolve) => setImmediate(resolve));
  // 쓰는 중에 엔진이 멈춘다.
  a.gone = true;
  a.dirty = false;
  assert.equal(r.schedule.latest(a), null);
  await assert.rejects(r.schedule.written(a, 10), /timeout/);
  const found = r.schedule.written(a, 5000);
  open();
  await taking;
  assert.equal((await found)?.id, 'id1');
});

test('keeping during a hung write returns at once and releases when it ends', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  a.edit();
  let open;
  a.writeGate = new Promise((resolve) => (open = resolve));
  await run(r, [a], 5);
  const taking = r.schedule.tick([a]);
  await new Promise((resolve) => setImmediate(resolve));
  await r.schedule.keep(a);
  assert.deepEqual(r.log, []);
  open();
  await taking;
  await new Promise((resolve) => setImmediate(resolve));
  a.dirty = false;
  await run(r, [a], 3);
  assert.deepEqual(r.log, ['write id1 a v1', 'release id1']);
});

test('a cell being edited is never drafted, however long it lasts', async () => {
  const r = rig();
  const a = doc('a', r.clock);
  let inCell = true;
  a.editing = () => inCell;
  a.edit();
  await run(r, [a], 200);
  assert.deepEqual(r.log, []);
  inCell = false;
  await run(r, [a], 1);
  assert.deepEqual(r.log, ['write id1 a v1']);
});
