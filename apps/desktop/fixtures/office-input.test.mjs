// Office 탭 입력 규칙: 맥 키 → LibreOfficeKit 키 코드, IME 조합, 바뀜 판정.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  composedInputs,
  composingInputs,
  DirtyState,
  inputEventInputs,
  KEY,
  keyInput,
  mayEdit,
  modifierBits,
  parseFonts,
  parseHeaders,
  parseState,
} from '../src/office-input.ts';

const press = (key, mods = {}, windows = false) =>
  keyInput({ key, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, isComposing: false, ...mods }, windows);

test('named keys carry the engine key code', () => {
  assert.deepEqual(press('Enter'), { type: 'key', char: 13, code: KEY.enter });
  assert.deepEqual(press('Tab', { shiftKey: true }), { type: 'key', char: 9, code: KEY.tab | KEY.shift });
  assert.deepEqual(press('Backspace'), { type: 'key', char: 0, code: KEY.backspace });
});

test('mac movement and deletion shortcuts', () => {
  const code = (key, mods) => press(key, mods).code;
  assert.equal(code('ArrowLeft', { metaKey: true }), KEY.home);
  assert.equal(code('ArrowRight', { metaKey: true, shiftKey: true }), KEY.end | KEY.shift);
  assert.equal(code('ArrowUp', { metaKey: true }), KEY.home | KEY.mod1);
  assert.equal(code('ArrowDown', { metaKey: true }), KEY.end | KEY.mod1);
  assert.equal(code('ArrowLeft', { altKey: true }), KEY.left | KEY.mod1);
  assert.equal(code('Backspace', { altKey: true }), KEY.backspace | KEY.mod1);
  assert.equal(code('Backspace', { metaKey: true }), KEY.backspace | KEY.mod1 | KEY.shift);
});

test('Windows: Ctrl is the command key', () => {
  const code = (key, mods) => press(key, mods, true).code;
  assert.equal(code('ArrowLeft', { ctrlKey: true }), KEY.left | KEY.mod1);
  assert.equal(code('Home', { ctrlKey: true, shiftKey: true }), KEY.home | KEY.mod1 | KEY.shift);
  assert.equal(code('Backspace', { ctrlKey: true }), KEY.backspace | KEY.mod1);
  assert.deepEqual(press('b', { ctrlKey: true }, true), { type: 'uno', command: '.uno:Bold' });
  assert.deepEqual(press('ㅠ', { ctrlKey: true, code: 'KeyB' }, true), { type: 'uno', command: '.uno:Bold' });
  assert.equal(press('z', { ctrlKey: true }, true), null);
  assert.equal(modifierBits({ ctrlKey: true, metaKey: false, altKey: false, shiftKey: false }, true), KEY.mod1);
});

test('command letters map to commands; menu shortcuts and plain letters are left alone', () => {
  assert.deepEqual(press('b', { metaKey: true }), { type: 'uno', command: '.uno:Bold' });
  assert.deepEqual(press('a', { metaKey: true }), { type: 'uno', command: '.uno:SelectAll' });
  for (const key of ['s', 'z', 'c', 'v', 'x', 'f', 'w']) assert.equal(press(key, { metaKey: true }), null);
  assert.equal(press('a'), null);
  assert.equal(press('한'), null);
});

test('keys that belong to the IME are not sent', () => {
  assert.equal(press('Backspace', { isComposing: true }), null);
  assert.equal(press('Enter', { isComposing: true }), null);
  assert.equal(press('Process'), null);
});

test('korean composition shows inline and commits once', () => {
  const steps = ['ㅎ', '하', '한'].flatMap(composingInputs);
  assert.deepEqual(steps.map((s) => [s.end, s.text]), [[false, 'ㅎ'], [false, '하'], [false, '한']]);
  assert.deepEqual(composedInputs('한').map((s) => [s.end, s.text]), [[false, '한'], [true, '한']]);
  // 지워서 조합을 거두는 경우.
  assert.deepEqual(composedInputs('').map((s) => [s.end, s.text]), [[false, ''], [true, '']]);
  // 조합이 낸 input 사건은 다시 보내지 않는다.
  assert.deepEqual(inputEventInputs('insertCompositionText', '한'), []);
  assert.deepEqual(inputEventInputs('insertFromComposition', '한'), []);
});

test('typed text: ascii as keys, the rest as committed text, in order', () => {
  assert.deepEqual(inputEventInputs('insertText', 'a가1'), [
    { type: 'key', char: 97, code: 0 },
    { type: 'text', end: false, text: '가' },
    { type: 'text', end: true, text: '가' },
    { type: 'key', char: 49, code: 0 },
  ]);
  assert.deepEqual(inputEventInputs('insertLineBreak', null), [{ type: 'key', char: 13, code: KEY.enter }]);
  assert.deepEqual(inputEventInputs('deleteContentBackward', null), []);
});

test('only input that can change the document counts as an edit', () => {
  assert.equal(mayEdit(press('ArrowLeft')), false);
  assert.equal(mayEdit(press('Enter')), true);
  assert.equal(mayEdit(press('Backspace')), true);
  assert.equal(mayEdit(press('ArrowLeft', { altKey: true })), false);
  assert.equal(mayEdit({ type: 'mouse', kind: 0, x: 0, y: 0, count: 1, buttons: 1, modifier: 0 }), false);
  assert.equal(mayEdit({ type: 'uno', command: '.uno:Bold' }), true);
  assert.equal(mayEdit({ type: 'uno', command: '.uno:ExecuteSearch' }), false);
  assert.equal(mayEdit({ type: 'uno', command: '.uno:GoToCell' }), false);
  assert.equal(mayEdit({ type: 'uno', command: '.uno:GoToStartOfDoc' }), false);
});

test('dirty: an untouched document stays clean, typing marks it at once', () => {
  const dirty = new DirtyState();
  dirty.engineModified(false);
  assert.equal(dirty.dirty, false);
  dirty.edited();
  assert.equal(dirty.dirty, true);
});

test('dirty: saving clears it unless something was typed while saving', () => {
  const dirty = new DirtyState();
  dirty.edited();
  dirty.engineModified(true);
  let mark = dirty.mark();
  dirty.edited();
  assert.equal(dirty.saved(mark), false);
  assert.equal(dirty.dirty, true);
  mark = dirty.mark();
  assert.equal(dirty.saved(mark), true);
  assert.equal(dirty.dirty, false);
});

test('dirty: the engine can take it back (undo to the saved text)', () => {
  const dirty = new DirtyState();
  dirty.edited();
  dirty.engineModified(true);
  dirty.engineModified(false);
  assert.equal(dirty.dirty, false);
});

test('engine payloads', () => {
  assert.deepEqual(parseState('.uno:Bold=true'), { command: '.uno:Bold', value: 'true' });
  assert.deepEqual(parseState('{"commandName":".uno:CharFontName","state":"Arial"}'), {
    command: '.uno:CharFontName',
    value: 'Arial',
  });
  assert.equal(parseState('junk'), null);
  const headers = parseHeaders(
    '{"rows":[{"text":0,"size":0},{"text":"1","size":17}],"columns":[{"text":0,"size":90},{"text":"B","size":180}]}',
  );
  assert.deepEqual(headers.rows, [{ label: '1', start: 0, end: 17 }]);
  assert.deepEqual(headers.columns, [{ label: 'B', start: 90, end: 180 }]);
  assert.deepEqual(parseFonts('{"commandValues":{"B":[],"A":[]}}'), ['A', 'B']);
});

test('a restored document stays dirty until it is saved', () => {
  const state = new DirtyState();
  state.hold();
  state.engineModified(false);
  assert.equal(state.dirty, true);
  assert.equal(state.saved(state.mark()), true);
  assert.equal(state.dirty, false);
});

// 깨지면: 저장한 발표 자료를 되돌린 뒤 닫을 때 묻지 않아 변경을 잃는다.
test('undo after a save makes a slide deck dirty although the engine says nothing', () => {
  const after = (slides, state) => {
    const dirty = new DirtyState();
    dirty.edited();
    dirty.saved(dirty.mark());
    dirty.historyMoved(slides, state);
    dirty.engineModified(false);
    return dirty.dirty;
  };
  assert.equal(after(true, 'enabled'), true);
  assert.equal(after(true, 'disabled'), false);
  assert.equal(after(false, 'enabled'), false);
});

// 깨지면: 저장하는 사이에 되돌린 것을 저장했다고 본다.
test('undo while a document is being saved keeps it dirty', () => {
  for (const slides of [true, false]) {
    const dirty = new DirtyState();
    dirty.edited();
    const mark = dirty.mark();
    dirty.historyMoved(slides, 'enabled');
    // 글 엔진은 앞서 저장한 내용으로 돌아가면 저장이 끝나기 전에 깨끗하다고 알린다.
    dirty.engineModified(false);
    assert.equal(dirty.saved(mark), false);
    assert.equal(dirty.dirty, true);
    dirty.engineModified(false);
    assert.equal(dirty.dirty, true);
    assert.equal(dirty.saved(dirty.mark()), true);
    assert.equal(dirty.dirty, false);
  }
});

// 깨지면: 고친 것이 사라진 탭이 저장할 것이 있다고 알린다.
test('a save taken before the engine was lost does not mark the tab', () => {
  const dirty = new DirtyState();
  dirty.edited();
  const mark = dirty.mark();
  dirty.discard();
  assert.equal(dirty.saved(mark), false);
  assert.equal(dirty.dirty, false);
});
