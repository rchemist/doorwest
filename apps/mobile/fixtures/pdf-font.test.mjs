// PDF 다국어 글꼴 시험. 화면 없이 pdf-write.ts를 직접 부른다.
// 사용: cd apps/mobile && node --test fixtures/pdf-font.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import fontkit from '@pdf-lib/fontkit';
import { PDFDocument, PDFName } from 'pdf-lib';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { writePdf } = await import(join(app, 'src/pdf-write.ts'));

const FILES = {
  kr: 'NotoSansKR-Form.woff',
  jp: 'NotoSansJP-Form.woff',
  sc: 'NotoSansSC-Form.woff',
  tc: 'NotoSansTC-Form.woff',
};
const bytesOf = (kind) => new Uint8Array(readFileSync(join(app, 'src/fonts', FILES[kind])));
const fkOf = (kind) => fontkit.create(readFileSync(join(app, 'src/fonts', FILES[kind])));
const hasAll = (fk, s) => [...s].every((c) => c === ' ' || fk.hasGlyphForCodePoint(c.codePointAt(0)));

// loadFont 호출 기록. 글꼴 파일은 readFileSync로 읽어 넘긴다.
const recorder = () => {
  const called = [];
  const load = async (kind) => { called.push(kind); return bytesOf(kind); };
  return { called, load };
};
const box = (text) => ({ page: 0, x: 50, y: 700, size: 12, text, rotate: 0 });
const blank = async () => {
  const d = await PDFDocument.create();
  d.addPage([595, 842]);
  return d.save();
};

test('네 글꼴이 각각 표본 글자를 모두 갖는다', () => {
  const samples = {
    kr: '가나다 Nguyễn Văn đ ơ ư Müller',
    jp: 'やまだ ヤマダ 山田太郎 東京都',
    sc: '张伟 北京市 签名',
    tc: '張偉 臺北市 簽名',
  };
  for (const [kind, s] of Object.entries(samples)) assert.ok(hasAll(fkOf(kind), s), `${kind} missing in ${s}`);
});

test('다섯 글상자(ko·vi·ja·zh-Hans·zh-Hant)를 넣으면 failed·missingChars가 비고 다시 열 수 있다', async () => {
  const r = recorder();
  const res = await writePdf(await blank(), [], [], [
    box('가나다라'), box('Nguyễn Văn đ ơ ư'), box('やまだ ヤマダ 山田太郎 東京都'),
    box('张伟 北京市 签名'), box('張偉 臺北市 簽名'),
  ], r.load);
  assert.deepEqual(res.failed, []);
  assert.deepEqual(res.missingChars, []);
  assert.ok(res.fontBytesUsed);
  // ko·vi는 kr, ja는 jp, 간체는 sc, 번체는 tc로 싣는다(기본 hanOrder kr·sc·tc·jp).
  assert.deepEqual(r.called, ['kr', 'jp', 'sc', 'tc']);
  const reopened = await PDFDocument.load(res.bytes);
  assert.equal(reopened.getPageCount(), 1);
});

test('ASCII뿐이면 글꼴을 한 번도 안 부른다', async () => {
  const r = recorder();
  const res = await writePdf(await blank(), [], [], [box('Hello')], r.load);
  assert.deepEqual(res.failed, []);
  assert.deepEqual(r.called, []);
  assert.ok(!res.fontBytesUsed);
});

test('어떤 글꼴에도 없는 글자는 그리지 않고 failed·missingChars에 담는다', async () => {
  const r = recorder();
  const res = await writePdf(await blank(), [], [], [box('ก ข')], r.load);
  assert.deepEqual(res.failed, ['ก ข']);
  assert.ok(res.missingChars.includes('ก'));
  assert.ok(res.missingChars.includes('ข'));
});

test('양식 칸에 "山田"을 넣으면 failed가 비고 외관 스트림이 생긴다', async () => {
  const d = await PDFDocument.create();
  const p = d.addPage([595, 842]);
  d.getForm().createTextField('name1').addToPage(p, { x: 50, y: 700, width: 200, height: 24 });
  const r = recorder();
  const res = await writePdf(await d.save(), [{ kind: 'text', name: 'name1', value: '山田' }], [], [], r.load);
  assert.deepEqual(res.failed, []);
  assert.deepEqual(res.missingChars, []);
  const out = await PDFDocument.load(res.bytes);
  assert.equal(out.getForm().getTextField('name1').getText(), '山田');
  const w = out.getForm().getTextField('name1').acroField.getWidgets()[0];
  assert.ok(w.dict.lookup(PDFName.of('AP')), 'appearance stream missing');
});
