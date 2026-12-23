// PDF 가리기 저장부(pdf-redact-core.ts) 시험: 가린 쪽의 원래 내용(글자·그림·양식 값)이 저장 파일에 남지 않아야 한다.
// 판정은 받는 쪽처럼 pdfjs로 글자를 뽑고, 파일 바이트(스트림을 풀어서)에서 직접 찾는다. 번호는 합성 값이다.
// 사용: cd apps/mobile && node --test fixtures/pdf-redact.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { inflateSync } from 'node:zlib';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, '..');
const { replacePageWithJpeg, purgeRedactedPages } = await import(join(app, 'src/pdf-redact-core.ts'));
const { PDFDocument, StandardFonts } = await import('pdf-lib');
const pdfjs = await import(join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));

const scanTest = readFileSync(join(here, 'scan-pdf.test.mjs'), 'utf8');
const sample = (name) => new Uint8Array(Buffer.from(new RegExp(`const ${name} = '([^']+)'`).exec(scanTest)[1], 'base64'));
const PORTRAIT = sample('PORTRAIT');
const LANDSCAPE = sample('LANDSCAPE');

const SECRET = 'SECRETRRN900101';
const FIELD = 'FIELDSECRET777';

async function makeDoc() {
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  const p1 = doc.addPage([300, 400]);
  p1.drawText(SECRET, { x: 20, y: 300, size: 14, font });
  p1.drawImage(await doc.embedJpg(LANDSCAPE), { x: 20, y: 100, width: 100, height: 75 });
  const form = doc.getForm();
  const tf = form.createTextField('who');
  tf.setText(FIELD);
  tf.addToPage(p1, { x: 20, y: 200, width: 150, height: 20 });
  const p2 = doc.addPage([300, 400]);
  p2.drawText('KEEPME page two', { x: 20, y: 300, size: 14, font });
  return Buffer.from(await doc.save({ useObjectStreams: false }));
}

// 파일 바이트와 풀린 모든 스트림을 이어 붙인다(글자 hex 표기 포함해 찾기 쉽게 대문자 hex도 덧붙인다).
function haystack(bytes) {
  const s = Buffer.from(bytes).toString('latin1');
  let all = s;
  for (const m of s.matchAll(/stream\r?\n([\s\S]*?)\r?\nendstream/g)) {
    const raw = Buffer.from(m[1], 'latin1');
    try { all += '\n' + inflateSync(raw).toString('latin1'); } catch { /* 풀 수 없는 스트림(JPEG 등) */ }
  }
  return all + '\n' + Buffer.from(all, 'latin1').toString('hex').toUpperCase();
}
const hex = (t) => Buffer.from(t, 'latin1').toString('hex').toUpperCase();
const has = (h, t) => h.includes(t) || h.includes(hex(t));

async function textOf(bytes) {
  const d = await pdfjs.getDocument({ data: new Uint8Array(bytes), useSystemFonts: true }).promise;
  let text = '';
  for (let i = 1; i <= d.numPages; i++) text += (await (await d.getPage(i)).getTextContent()).items.map((x) => x.str).join('') + '|';
  return { n: d.numPages, text };
}

test('기준: 가리기 전 파일에는 번호·양식 값이 있다', async () => {
  const src = await makeDoc();
  assert.ok(has(haystack(src), SECRET));
  assert.ok(has(haystack(src), FIELD));
});

test('가린 쪽: 글자·그림·양식 값이 저장 파일 어디에도 남지 않는다', async () => {
  const doc = await PDFDocument.load(await makeDoc(), { updateMetadata: false });
  const removed = [await replacePageWithJpeg(doc, 0, PORTRAIT, 300, 400)];
  const purged = purgeRedactedPages(doc, removed);
  assert.ok(purged > 0);
  const out = await doc.save({ useObjectStreams: false });
  const h = haystack(out);
  assert.ok(!has(h, SECRET), '가린 번호가 파일 바이트에 남음');
  assert.ok(!has(h, FIELD), '가린 쪽 양식 값이 파일에 남음');
  const { n, text } = await textOf(out);
  assert.equal(n, 2);
  assert.ok(!text.includes(SECRET), '추출한 글자에 번호가 남음');
  assert.ok(text.includes('KEEPME'), '가리지 않은 쪽은 그대로여야 한다');
  // 그림: 새 쪽의 JPEG 한 장만 남고 원래 그림(LANDSCAPE)은 없다
  assert.equal((Buffer.from(out).toString('latin1').match(/\/DCTDecode/g) ?? []).length, 1);
  // 양식 필드도 걷혔다
  const re = await PDFDocument.load(out);
  assert.equal(re.getForm().getFields().length, 0);
});

test('가리기를 하지 않으면 정리도 없다', async () => {
  const doc = await PDFDocument.load(await makeDoc());
  assert.equal(purgeRedactedPages(doc, []), 0);
});
