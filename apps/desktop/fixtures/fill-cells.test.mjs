import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fillCells, occupiedRefusal, pageNote } from '../src/fill-cells.ts';

const reply = (seq, applied = true, content = 'ok') => ({
  content: [{ type: 'text', text: content }],
  isError: !applied,
  structuredContent: { applied, changeSeqBefore: seq, changeSeqAfter: applied ? seq + 1 : seq, content },
});
const cells = [1, 2, 3].map((row) => ({ row, column: 2, text: String(row) }));

test('many cells become one result that spans every change', async () => {
  let seq = 4;
  const firsts = [];
  const { merged, done } = await fillCells(cells, async (_cell, first) => (firsts.push(first), reply(seq++)));
  assert.equal(done.length, 3);
  assert.deepEqual(firsts, [true, false, false]);
  const { applied, changeSeqBefore, changeSeqAfter } = merged.structuredContent;
  assert.deepEqual([applied, changeSeqBefore, changeSeqAfter], [true, 4, 7]);
  // 글만 읽는 클라이언트는 마지막 줄에서 변경 번호를 얻는다.
  assert.equal(JSON.parse(merged.content[0].text.split('\n').pop()).changeSeqAfter, 7);
});

test('a cell that cannot be set is named and the rest go on', async () => {
  let seq = 0;
  const { merged, done } = await fillCells(cells, async ({ row }) => (row === 2 ? reply(seq, false, 'no such cell') : reply(seq++)));
  assert.equal(done.length, 2);
  assert.match(merged.content[0].text, /Set 2 of 3 cells\. Not set:\nrow 2, column 2: no such cell/);
  assert.equal(merged.structuredContent.ok, false);
  assert.equal(merged.structuredContent.changeSeqAfter, 2);
});

test('a wrong table stops at the first cell with its own error', async () => {
  let calls = 0;
  const { merged, done } = await fillCells(cells, async () => (calls++, reply(0, false, 'text not found')));
  assert.equal(calls, 1);
  assert.equal(done.length, 0);
  assert.equal(merged.isError, true);
});

test('a changed page count is told once', () => {
  assert.equal(pageNote(1, 1), '');
  assert.equal(pageNote(undefined, undefined), '');
  assert.match(pageNote(1, 2), /now has 2 pages \(1 before/);
});

test('cells that already hold text stop the whole call', () => {
  assert.equal(occupiedRefusal(cells, ['', ' ', '']), null);
  assert.equal(occupiedRefusal(cells, ['1', '', '']), null);
  const text = occupiedRefusal(cells, ['보고 날짜', '', '']);
  assert.match(text, /^Nothing was written: .*row 1, column 2 holds "보고 날짜"\. /);
  assert.doesNotMatch(text, /row 2, column 2/);
});
