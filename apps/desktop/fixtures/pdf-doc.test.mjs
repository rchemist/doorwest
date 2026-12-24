// PDF 탭의 고친 내용·되돌리기·저장 표시.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const { PdfHistory } = await import('../src/pdf/pdf-doc.ts');

const sign = { bytes: new Uint8Array([1]), wPx: 10, hPx: 5 };
const put = (h) => h.add({ kind: 'sign', page: 0, x: 1, y: 2, w: 30, h: 15, sign });

test('undo and redo walk field values and placed items', () => {
  const h = new PdfHistory();
  assert.equal(h.dirty, false);
  h.setValues([{ name: 'name', value: '홍길동', original: '' }]);
  const item = put(h);
  h.update(item.id, { x: 40, w: 60, h: 30 });
  h.remove(item.id);
  assert.equal(h.state.items.length, 0);
  h.undo();
  assert.equal(h.state.items[0].x, 40);
  h.undo();
  assert.equal(h.state.items[0].x, 1);
  h.undo();
  h.undo();
  assert.equal(h.state.values.size, 0);
  assert.equal(h.pristine, true);
  assert.equal(h.dirty, false);
  assert.equal(h.undo(), false);
  h.redo();
  assert.equal(h.state.values.get('name'), '홍길동');
  assert.equal(h.dirty, true);
});

test('saved mark follows the state that was written, not the latest one', () => {
  const h = new PdfHistory();
  put(h);
  const written = h.rev;
  h.setValues([{ name: 'a', value: true, original: false }]); // 저장하는 동안의 편집
  h.markSaved(written);
  assert.equal(h.dirty, true);
  h.undo();
  assert.equal(h.dirty, false);
  h.undo(); // 저장한 뒤에도 되돌리기가 이어진다
  assert.equal(h.dirty, true);
});

test('no-op changes leave no step; a value back to the original is dropped', () => {
  const h = new PdfHistory();
  assert.equal(h.setValues([{ name: 'a', value: '', original: '' }]), false);
  const item = put(h);
  h.update(item.id, { x: 1 });
  h.undo();
  assert.equal(h.canUndo, false);
  h.setValues([{ name: 'a', value: 'x', original: '' }]);
  h.setValues([{ name: 'a', value: '', original: '' }]);
  assert.equal(h.state.values.size, 0);
  h.redo();
  put(h);
  assert.equal(h.canRedo, false);
});
