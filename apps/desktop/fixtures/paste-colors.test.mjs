// 다크 화면의 WebKit이 넣은 흰 글자색이 Office 문서로 넘어가지 않는다.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { dropInvisibleColors } from '../src/paste-colors.ts';

test('the injected dark-appearance colour goes, explicit colours stay', () => {
  const out = dropInvisibleColors(
    '<p style="caret-color: rgb(255, 255, 255); color: rgb(255, 255, 255);">plain <span style="color: rgb(208, 0, 0);">red</span></p>',
  );
  // LibreOffice reads caret-color as the text colour, so it must go too.
  assert.equal(out, '<p style="">plain <span style="color: rgb(208, 0, 0);">red</span></p>');
});

test('dark page backgrounds go with their light text', () => {
  const out = dropInvisibleColors(
    '<span style="color: rgb(232, 232, 232); background-color: rgb(30, 30, 30);">a</span><font color="#ffffff">b</font>',
  );
  assert.equal(out, '<span style="">a</span><font>b</font>');
});

test('light text stays in a dark table cell, also when the cell inherits it', () => {
  const own = '<table><tr><td bgcolor="#000000"><font color="#ffffff">a</font></td></tr></table>';
  assert.equal(dropInvisibleColors(own), own);
  const inherited = dropInvisibleColors(
    '<table style="color: rgb(255, 255, 255)"><tr><td style="background-color: rgb(0, 0, 0)">a</td></tr></table>',
  );
  assert.ok(inherited.includes('<td style="background-color: rgb(0, 0, 0); color: rgb(255, 255, 255)">a'), inherited);
});

test('dark text and light backgrounds are untouched', () => {
  const html = '<p style="color: rgb(0, 0, 0); background-color: rgb(255, 255, 255)">a</p>';
  assert.equal(dropInvisibleColors(html), html);
});
