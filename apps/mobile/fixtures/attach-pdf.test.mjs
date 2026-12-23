// 사본 붙여 보내기 순수 계산 시험: 가리기 좌표 변환, 줄이기 크기, PDF 뒤에 이미지 쪽 덧붙이기.
// 합성 JPEG는 scan-pdf.test.mjs의 합성 샘플(세로 300x400, 가로 400x300)을 읽어 쓴다.
// 사용: cd apps/mobile && node --test fixtures/attach-pdf.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, '..');
const { attachSize, dragToNorm, normToPixels, appendImagePages, ATTACH_MAX_SIDE, MIN_BOX } = await import(join(app, 'src/attach-pdf.ts'));
const { A4_W, A4_H } = await import(join(app, 'src/scan-pdf.ts'));
const { PDFDocument } = await import('pdf-lib');

const scanTest = readFileSync(join(here, 'scan-pdf.test.mjs'), 'utf8');
const sample = (name) => new Uint8Array(Buffer.from(new RegExp(`const ${name} = '([^']+)'`).exec(scanTest)[1], 'base64'));
const PORTRAIT = sample('PORTRAIT');
const LANDSCAPE = sample('LANDSCAPE');

test('줄이기: 긴 변을 상한 이하로, 비율 유지, 작은 그림은 키우지 않는다', () => {
  assert.deepEqual(attachSize(4000, 3000), { w: ATTACH_MAX_SIDE, h: 1350 });
  assert.deepEqual(attachSize(3000, 4000), { w: 1350, h: ATTACH_MAX_SIDE });
  assert.deepEqual(attachSize(800, 600), { w: 800, h: 600 });
  assert.deepEqual(attachSize(1800, 1800), { w: 1800, h: 1800 });
  assert.ok(ATTACH_MAX_SIDE >= 1600 && ATTACH_MAX_SIDE <= 2000);
});

test('끌기 → 비율 사각형: 점 순서와 무관, 밖으로 나간 부분은 자른다', () => {
  const a = dragToNorm(50, 20, 150, 80, 200, 100);
  const near = (r, e) => Object.keys(e).every((k) => Math.abs(r[k] - e[k]) < 1e-9);
  assert.ok(near(a, { x: 0.25, y: 0.2, w: 0.5, h: 0.6 }));
  assert.deepEqual(dragToNorm(150, 80, 50, 20, 200, 100), a); // 반대로 끌어도 같다
  assert.deepEqual(dragToNorm(-30, -10, 300, 400, 200, 100), { x: 0, y: 0, w: 1, h: 1 });
  assert.equal(dragToNorm(10, 10, 11, 11, 200, 100), null); // 손가락만 댄 정도는 가리개가 아니다
  assert.equal(dragToNorm(0, 0, 100, 1, 200, 100), null); // 높이가 너무 얇다
  assert.equal(dragToNorm(0, 0, 10, 10, 0, 100), null);
  assert.ok(MIN_BOX > 0);
});

test('비율 → 픽셀: 가장자리를 바깥으로 올려 틈이 없고 그림 안에 머문다', () => {
  assert.deepEqual(normToPixels({ x: 0.25, y: 0.2, w: 0.5, h: 0.6 }, 400, 300), { x: 100, y: 60, w: 200, h: 180 });
  const odd = normToPixels({ x: 0.333, y: 0.333, w: 0.3333, h: 0.3333 }, 100, 100);
  assert.deepEqual(odd, { x: 33, y: 33, w: 34, h: 34 }); // 33.3→33, 66.63→67
  const full = normToPixels({ x: 0, y: 0, w: 1, h: 1 }, 640, 480);
  assert.deepEqual(full, { x: 0, y: 0, w: 640, h: 480 });
  // 화면 크기와 구울 크기가 달라도 같은 자리: 화면(200x100)에서 끈 상자 = 구울 그림(1800x900)의 같은 비율
  const r = dragToNorm(20, 10, 120, 60, 200, 100);
  assert.deepEqual(normToPixels(r, 1800, 900), { x: 180, y: 90, w: 900, h: 450 });
});

async function basePdf(pages) {
  const d = await PDFDocument.create();
  for (let i = 0; i < pages; i++) d.addPage([595.28, 841.89]);
  return d.save();
}

test('PDF 뒤에 이미지 쪽: 쪽 수 N+k, 원본 쪽 그대로, 쪽 크기는 비율을 지킨 A4', async () => {
  const src = await basePdf(2);
  const out = await appendImagePages(src, [PORTRAIT, LANDSCAPE]);
  const d = await PDFDocument.load(out);
  assert.equal(d.getPageCount(), 4);
  const [p0, p1, p2, p3] = d.getPages().map((p) => p.getSize());
  assert.ok(Math.abs(p0.width - 595.28) < 0.01 && Math.abs(p1.height - 841.89) < 0.01); // 원본 쪽 크기 그대로
  assert.ok(Math.abs(p2.width - A4_W) < 1e-6 && Math.abs(p2.width / p2.height - 0.75) < 1e-6); // 세로 사진
  assert.ok(Math.abs(p3.height - A4_W) < 1e-6 && Math.abs(p3.width / p3.height - 4 / 3) < 1e-6); // 가로 사진
  // 원본 바이트는 바뀌지 않는다
  assert.equal((await PDFDocument.load(src)).getPageCount(), 2);
});

test('이미지가 없으면 원본 그대로, 깨진 JPEG는 오류', async () => {
  const src = await basePdf(1);
  assert.equal(await appendImagePages(src, []), src);
  await assert.rejects(() => appendImagePages(src, [new Uint8Array([1, 2, 3])]));
});

test('암호 PDF: 풀어서 붙이고 같은 암호로 다시 잠근다(암호 없이는 안 열리고, 쪽은 N+k)', async () => {
  const { relockPdf, unlockPdf } = await import(join(app, 'src/pdf-lock.ts'));
  const locked = await relockPdf(new Uint8Array(await basePdf(2)), 'pw-synthetic');
  const out = await appendImagePages(locked, [PORTRAIT], 'pw-synthetic');
  // 다시 잠겼다: 암호 없이는 읽히지 않고, 암호로 풀면 쪽이 3장이다.
  const { PDFDocument: P2 } = await import(join(app, 'node_modules/@cantoo/pdf-lib/cjs/index.js'));
  await assert.rejects(() => P2.load(out));
  assert.equal((await P2.load(out, { password: 'pw-synthetic' })).getPageCount(), 3);
  // 붙인 쪽 스트림이 암호로 풀려 이미지 쪽이 그려진다(깨진 스트림이면 여기서 터진다).
  const un = await P2.load(await unlockPdf(out, 'pw-synthetic'), { ignoreEncryption: true });
  assert.equal(un.getPages()[2].node.Resources().lookup(/** XObject */ (await import(join(app, 'node_modules/@cantoo/pdf-lib/cjs/index.js'))).PDFName.of('XObject')) !== undefined, true);
});
