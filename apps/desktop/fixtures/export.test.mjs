// 형식 고르기·파일 이름·빠지는 것 알림, 그리고 HWP 바꾸기를 앱 모듈 그대로 시험한다.
// 문서는 엔진으로 만든 합성 문서다.
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';

const { LOSS_TEXT } = await import('../src/convert-losses.ts');
const { exportFormats, extensionOf, isCross, keepsPassword, lossNotes, modernOf, pagePaths, saveAsFormats, targetPath, withExtension, LABELS } = await import(
  '../src/export-formats.ts'
);
const { htmlToText, toHtml, toHwpFormat, toText } = await import('../src/hwp-convert.ts');
const { en } = await import('../src/i18n-en.ts');

test('save as offers only formats that stay editable in the same family', () => {
  assert.deepEqual(saveAsFormats('hwp'), ['hwpx', 'hwp', 'docx']);
  assert.deepEqual(saveAsFormats('hwpx'), ['hwpx', 'hwp', 'docx']);
  assert.deepEqual(saveAsFormats('docx'), ['docx', 'odt', 'hwpx']);
  assert.deepEqual(saveAsFormats('odt'), ['docx', 'odt']);
  assert.deepEqual(saveAsFormats('xlsx'), ['xlsx', 'ods']);
  assert.deepEqual(saveAsFormats('odp'), ['pptx', 'odp']);
  assert.deepEqual(saveAsFormats('pdf'), []);
});

test('an old Office file is saved as a new file in the new format, never in its own', () => {
  for (const [old, modern] of [['doc', 'docx'], ['xls', 'xlsx'], ['ppt', 'pptx']]) {
    assert.equal(modernOf(old), modern);
    assert.equal(saveAsFormats(old)[0], modern);
    assert.ok(!saveAsFormats(old).includes(old) && !exportFormats(old).includes(old));
    assert.ok(exportFormats(old).includes(modern) && exportFormats(old).includes('pdf'));
    assert.deepEqual(lossNotes(old, modern), []);
  }
  assert.equal(modernOf('docx'), null);
  assert.equal(isCross('doc', 'hwpx'), true);
  assert.equal(lossNotes('doc', 'odt').length, 1);
});

test('export offers the other format of the family and the copy-only formats', () => {
  assert.deepEqual(exportFormats('hwpx'), ['hwp', 'docx', 'pdf', 'png', 'txt', 'html']);
  assert.deepEqual(exportFormats('docx'), ['odt', 'hwpx', 'pdf', 'png', 'txt', 'html']);
  assert.deepEqual(exportFormats('ods'), ['xlsx', 'pdf', 'png', 'csv', 'html']);
  assert.deepEqual(exportFormats('pptx'), ['odp', 'pdf', 'png']);
  assert.deepEqual(exportFormats('other'), []);
});

test('file names swap the extension and number page images in page order', () => {
  assert.equal(withExtension('보고서.hwp', 'hwpx'), '보고서.hwpx');
  assert.equal(withExtension('v1.2 초안.docx', 'pdf'), 'v1.2 초안.pdf');
  assert.equal(withExtension('제목 없음', 'txt'), '제목 없음.txt');
  assert.equal(extensionOf('/a.b/C.HWPX'), 'hwpx');
  assert.equal(extensionOf('/a.b/readme'), '');
  assert.deepEqual(pagePaths('/x/a.png', 1), ['/x/a.png']);
  assert.deepEqual(pagePaths('/x/a.png', 2), ['/x/a-1.png', '/x/a-2.png']);
  assert.equal(pagePaths('/x/a.png', 12)[0], '/x/a-01.png');
});

test('a name without the chosen extension is completed and counts as not yet asked about', () => {
  assert.deepEqual(targetPath('/x/a.hwpx', 'hwpx'), { path: '/x/a.hwpx', asked: '/x/a.hwpx' });
  assert.deepEqual(targetPath('/x/A.PDF', 'pdf'), { path: '/x/A.PDF', asked: '/x/A.PDF' });
  assert.deepEqual(targetPath('/x/a', 'docx'), { path: '/x/a.docx', asked: null });
  assert.deepEqual(targetPath('/x/a.hwp', 'hwpx'), { path: '/x/a.hwp.hwpx', asked: null });
});

test('every lossy conversion says what is lost, faithful ones say nothing', () => {
  for (const [kind, format] of [['hwp', 'pdf'], ['docx', 'png'], ['docx', 'docx'], ['hwp', 'hwpx']]) {
    assert.deepEqual(lossNotes(kind, format), [], `${kind}->${format}`);
  }
  for (const [kind, format] of [['hwp', 'txt'], ['hwpx', 'html'], ['docx', 'odt'], ['xlsx', 'csv'], ['odp', 'pptx'], ['odt', 'txt']]) {
    assert.ok(lossNotes(kind, format).length > 0, `${kind}->${format}`);
  }
});

test('every format name and loss notice has an English text', () => {
  const kinds = ['hwp', 'hwpx', 'docx', 'odt', 'xlsx', 'ods', 'pptx', 'odp'];
  const keys = new Set(Object.values(LABELS));
  for (const kind of kinds) for (const format of exportFormats(kind)) lossNotes(kind, format).forEach((n) => keys.add(n));
  assert.deepEqual([...keys].filter((k) => !(k in en) && /[가-힣]/.test(k)), []);
});

test('table rows become tab separated lines and paragraphs separate lines', () => {
  const html =
    '<p><span>a &amp; b</span></p>\n<table>\n<tr>\n<td>\n<p><span>1</span></p>\n<p><span>1b</span></p>\n</td>\n<td>\n</td>\n<td>\n<table>\n<tr>\n<td>\n<p>n</p>\n</td>\n</tr>\n</table>\n</td>\n</tr>\n</table>\n<p><span>end</span></p>\n';
  assert.equal(htmlToText(html), 'a & b\n1 1b\t\tn\nend\n');
});

const core = new URL('../../mobile/vendor/rhwp-core/', import.meta.url);
const rhwp = await import(new URL('rhwp.js', core));
globalThis.measureTextWidth = (_font, text) => [...text].length * 10;
rhwp.initSync({ module: readFileSync(new URL('rhwp_bg.wasm', core)) });

/** 8×8 빨간 PNG. */
const PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEklEQVR42mN4Il+PFTEMLQkAJfFfwRQ5p5wAAAAASUVORK5CYII=',
  'base64',
);

function synthetic() {
  const doc = new rhwp.HwpDocument(readFileSync(new URL('../public/templates/blank.hwpx', import.meta.url)));
  doc.createBlankDocument();
  doc.insertText(0, 0, 0, '합성 제목 Synthetic');
  doc.splitParagraph(0, 0, doc.getParagraphLength(0, 0));
  doc.createTable(0, 1, 0, 2, 2);
  const table = JSON.parse(doc.getPageControlLayout(0)).controls.find((c) => c.type === 'table');
  ['표1가', '표1나', '표2가', 'Cell22'].forEach((v, i) => doc.insertTextInCell(0, table.paraIdx, table.controlIdx, i, 0, 0, v));
  doc.insertPicture(0, doc.getParagraphCount(0) - 1, 0, '', PNG, 7200, 7200, 8, 8, 'png', 'picture');
  return doc;
}

function contents(bytes) {
  const doc = new rhwp.HwpDocument(bytes);
  const html = toHtml(doc, 't');
  return { text: toText(doc), images: (html.match(/<img /g) ?? []).length };
}

const EXPECTED = { text: '합성 제목 Synthetic\n표1가\t표1나\n표2가\tCell22\n', images: 1 };

test('HWP and HWPX convert both ways keeping text, table and picture', () => {
  for (const first of ['hwp', 'hwpx']) {
    const source = toHwpFormat(synthetic(), first);
    assert.equal(source.lost, 0);
    assert.deepEqual(contents(source.bytes), EXPECTED, first);
    for (const second of ['hwp', 'hwpx']) {
      const out = toHwpFormat(new rhwp.HwpDocument(source.bytes), second);
      assert.equal(out.lost, 0);
      assert.deepEqual(contents(out.bytes), EXPECTED, `${first}->${second}`);
    }
  }
});

test('the web page carries the title, the table and the picture inside the file', () => {
  const html = toHtml(synthetic(), 'a<b>.hwp');
  assert.match(html, /<title>a&lt;b&gt;\.hwp<\/title>/);
  assert.match(html, /<table /);
  assert.match(html, /src="data:image\/png;base64,/);
});

test('crossing to another family is reported by the converter, not by fixed notes', () => {
  for (const [kind, format] of [['hwp', 'docx'], ['hwpx', 'docx'], ['docx', 'hwpx']]) {
    assert.ok(isCross(kind, format), `${kind}->${format}`);
    assert.deepEqual(lossNotes(kind, format), []);
  }
  for (const [kind, format] of [['odt', 'hwpx'], ['docx', 'hwp'], ['hwp', 'hwpx']]) assert.ok(!isCross(kind, format), `${kind}->${format}`);
  assert.deepEqual(['hwp', 'hwpx', 'docx', 'pdf', 'txt'].filter(keepsPassword), ['hwp', 'hwpx']);
});

test('every loss the converter can report has a Korean and an English text', () => {
  const root = new URL('../../../crates/dw-convert/src/', import.meta.url);
  const codes = new Set();
  for (const file of readdirSync(root, { recursive: true }).filter((f) => f.endsWith('.rs'))) {
    const source = readFileSync(new URL(file, root), 'utf8');
    // `add("code", "what")`와 (코드, 설명) 표의 두 모양. 설명은 빈칸이 있는 영어다.
    for (const [, code] of source.matchAll(/\(\s*"([a-zA-Z]+(?:\.[a-zA-Z]+)?)",\s*"[^"\n]* [^"\n]*"\s*,?\s*\)/g)) codes.add(code);
    for (const [, code] of source.matchAll(/\.add\(\s*"([a-zA-Z]+(?:\.[a-zA-Z]+)?)",/g)) codes.add(code);
  }
  assert.ok(codes.size > 60, `found ${codes.size}`);
  assert.deepEqual([...codes].filter((c) => !LOSS_TEXT[c]), []);
  assert.deepEqual(Object.values(LOSS_TEXT).filter((k) => !(k in en)), []);
});
