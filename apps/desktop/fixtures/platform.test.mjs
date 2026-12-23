import assert from 'node:assert/strict';
import { test } from 'node:test';

import { folderOf, isAbsolutePath, shortcutLabel } from '../src/platform.ts';

test('folders come from both path styles and keep the root separator', () => {
  assert.equal(folderOf('/a/b/c.hwp'), '/a/b');
  assert.equal(folderOf('/c.hwp'), '/');
  assert.equal(folderOf('C:\\a\\c.hwp'), 'C:\\a');
  assert.equal(folderOf('C:\\c.hwp'), 'C:\\');
  assert.equal(folderOf('c.hwp'), undefined);
});

test('absolute paths are recognised on both systems', () => {
  for (const p of ['/a', 'C:\\a', 'd:/a', '\\\\server\\share\\a']) assert.ok(isAbsolutePath(p), p);
  for (const p of ['a', './a', 'C:a']) assert.ok(!isAbsolutePath(p), p);
});

test('mac shortcut marks become Windows names', () => {
  assert.equal(shortcutLabel('⇧⌘S', true), 'Ctrl+Shift+S');
  assert.equal(shortcutLabel('⇧⌘S', false), '⇧⌘S');
});
