// 암호 PDF 다시 잠그기(pdf-lock.ts relockPdf) 시험: 잠금 → 열기 → 고치기 → 저장해도 암호 방식·허용 권한(P)이 그대로고,
// 암호 없이는 열리지 않으며 권한을 풀 수 없다. 합성 문서만 쓴다. 사용: cd apps/mobile && node --test fixtures/pdf-relock.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const L = await import(join(app, 'src/pdf-lock.ts'));
const { PDFDocument, StandardFonts } = await import(join(app, 'node_modules/@cantoo/pdf-lib/cjs/index.js'));
const pdfjs = await import(join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));

async function lock(algorithm, permissions, owner = 'own-secret') {
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  doc.addPage([200, 200]).drawText('hello', { x: 10, y: 100, font });
  doc.encrypt({ userPassword: 'upw', ownerPassword: owner, permissions, algorithm, allowWeakCryptography: algorithm.startsWith('RC4') });
  return new Uint8Array(await doc.save());
}
const opens = async (bytes, password) => {
  try { const task = pdfjs.getDocument({ data: bytes.slice(), password, useSystemFonts: true }); await task.promise; await task.destroy(); return true; } catch (e) { if (process.env.DBG) console.log('opens err', password, e.name, e.message); return false; }
};
// 고치기 흐름: 풀기 → (평문에서 고침) → 다시 잠그기
async function editCycle(src) {
  const plain = await L.unlockPdf(src, 'upw');
  const d = await PDFDocument.load(plain);
  d.getPage(0).drawText('edited', { x: 10, y: 50 });
  return L.relockPdf(new Uint8Array(await d.save()), 'upw', src);
}

for (const algorithm of ['AES-256', 'AES-128', 'RC4-128']) {
  test(`${algorithm}: 인쇄·복사 제한이 고친 뒤에도 그대로, 같은 암호가 필요하다`, async () => {
    const perms = { printing: 'lowResolution', modifying: false, copying: false, annotating: false, fillingForms: true, contentAccessibility: true, documentAssembly: false };
    const src = await lock(algorithm, perms);
    const before = await L.readEncryption(src);
    const out = await editCycle(src);
    const after = await L.readEncryption(out);
    assert.ok(before && after);
    assert.equal(after.algorithm, before.algorithm);
    assert.deepEqual(after.permissions, before.permissions);
    assert.equal(after.permissions.copying, false);
    assert.equal(after.permissions.modifying, false);
    assert.equal(after.allAllowed, false);
    assert.equal(await opens(out, 'upw'), true);
    assert.equal(await opens(out, 'wrong'), false);
    assert.equal(await opens(out, ''), false);
    // 입력한 암호가 소유자 암호가 아니므로 원래 소유자 암호로는 열리지 않는다(새 무작위 소유자 암호)
    assert.equal(await opens(out, 'own-secret'), false);
  });
}

test('제한 없는 문서는 전부 허용 그대로, 암호 필요', async () => {
  const all = { printing: 'highResolution', modifying: true, copying: true, annotating: true, fillingForms: true, contentAccessibility: true, documentAssembly: true };
  const src = await lock('AES-256', all);
  const out = await editCycle(src);
  const after = await L.readEncryption(out);
  assert.equal(after.allAllowed, true);
  assert.equal(await opens(out, 'upw'), true);
  assert.equal(await opens(out, ''), false);
});

test('원본 정보 없이 부르면 예전처럼 AES-256·전체 허용', async () => {
  const doc = await PDFDocument.create();
  doc.addPage([100, 100]);
  const out = await L.relockPdf(new Uint8Array(await doc.save()), 'pw');
  const info = await L.readEncryption(out);
  assert.equal(info.algorithm, 'AES-256');
  assert.equal(info.allAllowed, true);
});
