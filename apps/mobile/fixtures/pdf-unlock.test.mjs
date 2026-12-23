// 잠금 풀기(pdf-lock.ts) 시험. AI에게 넘기기 "파일로"의 PDF 문서 길은 암호 문서를 푼 평문으로
// 보낸다(다시 잠그지 않는다) — e2e에는 암호 fixture가 없으므로 여기서 도우미를 바로 시험한다.
// 받는 쪽(AI 앱) 입장에서 보는 것이므로 pdfjs가 암호 없이 열고 글자를 뽑는지로 판정한다.
// 번호는 모두 가짜(검증 숫자만 맞춘 합성 값)다. 사용: cd apps/mobile && node --test fixtures/pdf-unlock.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const L = await import(join(app, 'src/pdf-lock.ts'));
const { PDFDocument, StandardFonts, rgb } = await import(join(app, 'node_modules/@cantoo/pdf-lib/cjs/index.js'));
const pdfjs = await import(join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));

// 합성 한 쪽 PDF: Helvetica로 합성 주민번호를 적는다.
async function makePiiPdf() {
  const doc = await PDFDocument.create();
  const page = doc.addPage([595, 842]);
  const font = await doc.embedFont(StandardFonts.Helvetica);
  page.drawText('resident no. 900101-1234568', { x: 50, y: 760, size: 14, font, color: rgb(0.1, 0.1, 0.1) });
  return Buffer.from(await doc.save());
}

// 받는 앱과 같이: 암호 없이 열어 한 쪽씩 글자를 문의 글로 합친다.
async function openWithoutPassword(bytes) {
  const d = await pdfjs.getDocument({ data: new Uint8Array(bytes), useSystemFonts: true }).promise;
  let text = '';
  for (let i = 1; i <= d.numPages; i++) text += (await (await d.getPage(i)).getTextContent()).items.map((x) => x.str).join('');
  return { numPages: d.numPages, text };
}

test('잠긴 파일은 암호 없이는 못 열고, unlockPdf 결과는 암호 없이 열린다', async () => {
  const plain = await makePiiPdf();
  const locked = await L.relockPdf(new Uint8Array(plain), '가짜암호1234');
  await assert.rejects(() => openWithoutPassword(new Uint8Array(locked)), /password/i, '잠긴 채로는 받는 쪽이 못 연다(준비 확인)');
  const out = await L.unlockPdf(new Uint8Array(locked), '가짜암호1234');
  const opened = await openWithoutPassword(out);
  assert.equal(opened.numPages, 1);
  assert.ok(opened.text.includes('900101-1234568'), '푼 평문에 글자가 남는다');
});

test('잘못된 암호는 거절한다', async () => {
  const locked = await L.relockPdf(new Uint8Array(await makePiiPdf()), '가짜암호1234');
  await assert.rejects(() => L.unlockPdf(new Uint8Array(locked), '다른암호'));
});

test('실제 길과 같은 재잠금→풀기 왕복도 받는 쪽에서 암호 없이 열린다', async () => {
  // buildSendPdf의 PDF 문서 길: 잠긴 바이트 → checkPdf가 풀어 점검·가리고 같은 암호로 다시 잠근
  // 사본(masked() = relockPdf(out, pw)) → unlockPdf로 마무리. 결과는 다시 잠그지 않는다.
  // (pdf-redact.ts는 확장자 없는 임포트라 노드 시험에서 바로 못 부르므로 masked()의 재잠금을 흉내 낸다.)
  const plain = await makePiiPdf();
  const masked = await L.relockPdf(new Uint8Array(plain), '가짜암호1234'); // masked()가 내는 잠긴 사본
  const out = await L.unlockPdf(masked, '가짜암호1234');
  const opened = await openWithoutPassword(out);
  assert.ok(opened.text.includes('900101-1234568'));
});
