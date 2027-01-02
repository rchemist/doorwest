import assert from 'node:assert/strict';
import { test } from 'node:test';

import { hasDiagram, isOdp, loadName } from '../src/slide-draft.ts';

const bytes = (text) => new TextEncoder().encode(text);
/** 첫 항목이 `name`이고 내용이 `data`인 zip의 머리. */
const zip = (name, data) => bytes(`PK\x03\x04${'\0'.repeat(26)}${name}${data}PK\x01\x02`);
const odp = zip('mimetype', 'application/vnd.oasis.opendocument.presentation');

test('only an ODF presentation is taken for ODP', () => {
  assert.equal(isOdp(odp), true);
  assert.equal(isOdp(zip('mimetype', 'application/vnd.oasis.opendocument.text')), false);
  assert.equal(isOdp(zip('[Content_Types].xml', '<Types/>')), false);
  assert.equal(isOdp(new Uint8Array()), false);
});

test('ODP bytes are opened under an .odp name, other bytes keep their name', () => {
  assert.equal(loadName(odp, '발표.v2.pptx'), '발표.v2.odp');
  assert.equal(loadName(odp, 'deck.ODP'), 'deck.ODP');
  assert.equal(loadName(zip('[Content_Types].xml', ''), 'deck.pptx'), 'deck.pptx');
});

test('new-format bytes under an old Office name are opened as the new format', () => {
  const ooxml = zip('[Content_Types].xml', '');
  const ole = new Uint8Array([0xd0, 0xcf, 0x11, 0xe0]);
  assert.equal(loadName(ooxml, '보고서.doc'), '보고서.docx');
  assert.equal(loadName(ooxml, 'B.XLS'), 'B.XLSx');
  assert.equal(loadName(odp, '발표.ppt'), '발표.odp');
  assert.equal(loadName(ole, '보고서.doc'), '보고서.doc');
});

test('a diagram part is found in a PPTX', () => {
  assert.equal(hasDiagram(zip('ppt/diagrams/data1.xml', '<x/>')), true);
  assert.equal(hasDiagram(zip('ppt/slides/slide1.xml', 'ppt/diagram')), false);
});
