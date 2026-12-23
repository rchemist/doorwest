// 스캔 JPEG → PDF 변환(scan-pdf.ts) 시험. 합성 JPEG 2장(세로 300x400, 가로 400x300).
// 사용: cd apps/mobile && node --test fixtures/scan-pdf.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { fitA4, scanName, jpegsToPdf, A4_W, A4_H } = await import(join(app, 'src/scan-pdf.ts'));
const { PDFDocument, PDFName, PDFDict } = await import('pdf-lib');
const pdfjs = await import(join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));

const PORTRAIT = '/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA0JCgsKCA0LCgsODg0PEyAVExISEyccHhcgLikxMC4pLSwzOko+MzZGNywtQFdBRkxOUlNSMj5aYVpQYEpRUk//2wBDAQ4ODhMREyYVFSZPNS01T09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT0//wAARCAGQASwDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwCrRRRXkH0gUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQB/9k=';
const LANDSCAPE = '/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA0JCgsKCA0LCgsODg0PEyAVExISEyccHhcgLikxMC4pLSwzOko+MzZGNywtQFdBRkxOUlNSMj5aYVpQYEpRUk//2wBDAQ4ODhMREyYVFSZPNS01T09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT0//wAARCAEsAZADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwCjRRRXvHiBRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFAH/9k=';
const bytes = (b64) => new Uint8Array(Buffer.from(b64, 'base64'));

test('쪽 크기: 비율을 지키며 A4 상자에 꽉 맞춘다', () => {
  const p = fitA4(300, 400);
  assert.ok(Math.abs(p.width - A4_W) < 1e-6 && p.height <= A4_H && Math.abs(p.width / p.height - 0.75) < 1e-9); // 3:4는 A4보다 넓어 폭에 맞는다
  const l = fitA4(400, 300);
  assert.ok(Math.abs(l.height - A4_W) < 1e-6 && l.width <= A4_H && Math.abs(l.width / l.height - 4 / 3) < 1e-9);
  const wide = fitA4(2000, 500); // 폭이 A4 가로를 채운다
  assert.ok(Math.abs(wide.width - A4_H) < 1e-6 && wide.height < A4_W);
});

test('이름: 스캔_YYYY-MM-DD.pdf', () => {
  assert.equal(scanName(new Date(2026, 10, 24)), '스캔_2026-11-24.pdf');
  assert.equal(scanName(new Date(2026, 0, 5)), '스캔_2026-01-05.pdf');
});

test('JPEG 2장 → PDF 2쪽, 쪽 크기·이미지 그대로', async () => {
  const out = await jpegsToPdf([bytes(PORTRAIT), bytes(LANDSCAPE)]);
  assert.equal(new TextDecoder().decode(out.slice(0, 5)), '%PDF-');
  const doc = await PDFDocument.load(out);
  assert.equal(doc.getPageCount(), 2);
  const [a, b] = doc.getPages().map((p) => p.getSize());
  assert.ok(Math.abs(a.width - A4_W) < 0.01 && Math.abs(a.height - (A4_W * 4) / 3) < 0.01);
  assert.ok(Math.abs(b.height - A4_W) < 0.01 && Math.abs(b.width - (A4_W * 4) / 3) < 0.01);
  // JPEG은 다시 인코딩하지 않고 DCTDecode 그대로 들어간다
  const raw = Buffer.from(out).toString('latin1');
  assert.equal((raw.match(/\/DCTDecode/g) ?? []).length, 2);
});

test('쪽이 없으면 오류', async () => {
  await assert.rejects(() => jpegsToPdf([]));
});

// --- 보이지 않는 글자 층 ---

// 시험 입력으로 정의한 줄 상자(0~1, 왼쪽 위 원점). 한국어·라틴·숫자·한자·비 BMP를 함께 본다.
const LINES_1 = [
  { text: '안녕하세요 도어웨스트', x: 0.10, y: 0.08, w: 0.55, h: 0.05 },
  { text: 'Total 2,000,000원', x: 0.30, y: 0.30, w: 0.40, h: 0.04 },
  { text: '合計 𠮷', x: 0.42, y: 0.62, w: 0.16, h: 0.06 },
];
const LINES_2 = [{ text: '제출 기한 12월 5일까지', x: 0.05, y: 0.45, w: 0.60, h: 0.045 }];

async function pdfjsTexts(out, pageNumbers) {
  const doc = await pdfjs.getDocument({ data: new Uint8Array(out), useSystemFonts: true }).promise;
  const texts = [];
  for (const n of pageNumbers) {
    const content = await (await doc.getPage(n)).getTextContent();
    texts.push(content.items.map((item) => item.str).join(''));
  }
  return texts;
}

test('글자 층: 줄 글이 PDF에서 순서대로 추출된다', async () => {
  const out = await jpegsToPdf([
    { jpeg: bytes(PORTRAIT), lines: LINES_1 },
    { jpeg: bytes(LANDSCAPE), lines: LINES_2 },
  ]);
  assert.equal(new TextDecoder().decode(out.slice(0, 5)), '%PDF-');
  const [t1, t2] = await pdfjsTexts(out, [1, 2]);
  const i1 = t1.indexOf('안녕하세요 도어웨스트');
  const i2 = t1.indexOf('Total 2,000,000원');
  const i3 = t1.indexOf('合計 𠮷');
  assert.ok(i1 >= 0, `1쪽 한국어: ${JSON.stringify(t1)}`);
  assert.ok(i2 > i1, `1쪽 순서(한국어 → 라틴·숫자): ${JSON.stringify(t1)}`);
  assert.ok(i3 > i2, `1쪽 순서(숫자 → 한자·비 BMP): ${JSON.stringify(t1)}`);
  assert.ok(t2.includes('제출 기한 12월 5일까지'), `2쪽: ${JSON.stringify(t2)}`);
  // JPEG은 여전히 다시 인코딩 없이 DCTDecode, 쪽마다 한 번
  const raw = Buffer.from(out).toString('latin1');
  assert.equal((raw.match(/\/DCTDecode/g) ?? []).length, 2);
});

test('글자 층: pdftotext로도 같은 글이 나온다(있을 때만)', async () => {
  const missing = spawnSync('pdftotext', ['-v'], { stdio: 'ignore' }).error;
  if (missing) return; // pdftotext가 없는 기기에서는 건너뛴다
  const { mkdtempSync, writeFileSync, rmSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const dir = mkdtempSync(join(tmpdir(), 'scan-pdf-'));
  try {
    const pdfPath = join(dir, 'sample.pdf');
    writeFileSync(pdfPath, await jpegsToPdf([{ jpeg: bytes(PORTRAIT), lines: LINES_1 }]));
    const res = spawnSync('pdftotext', ['-enc', 'UTF-8', pdfPath, '-'], { encoding: 'utf8' });
    assert.equal(res.status, 0, `pdftotext 실패: ${res.stderr}`);
    assert.ok(res.stdout.includes('안녕하세요 도어웨스트'), `한국어: ${JSON.stringify(res.stdout)}`);
    assert.ok(res.stdout.includes('Total 2,000,000원'), `라틴·숫자: ${JSON.stringify(res.stdout)}`);
    assert.ok(res.stdout.includes('合計'), `한자: ${JSON.stringify(res.stdout)}`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('글자 층 위치: 추출 항목이 줄 상자 안에 들어온다(±2pt)', async () => {
  const out = await jpegsToPdf([{ jpeg: bytes(PORTRAIT), lines: LINES_1 }]);
  const { width, height } = (await PDFDocument.load(out)).getPage(0).getSize();
  const doc = await pdfjs.getDocument({ data: new Uint8Array(out), useSystemFonts: true }).promise;
  const items = (await (await doc.getPage(1)).getTextContent()).items;
  for (const line of LINES_1) {
    // 추출기는 띄어쓰기에서 항목을 나눌 수 있으므로 줄 첫 낱말로 줄의 시작 항목을 찾는다
    const token = line.text.split(' ')[0];
    const item = items.find((it) => it.str.startsWith(token));
    assert.ok(item, `줄마다 항목이 있어야: ${line.text} / ${JSON.stringify(items.map((i) => i.str))}`);
    const [ex, ey] = [item.transform[4], item.transform[5]];
    const x = line.x * width;
    const w = line.w * width;
    const h = line.h * height;
    const bottom = height - (line.y + line.h) * height;
    const baseline = bottom + h * 0.25; // 내려선 규약: 상자 아래에서 1/4 위
    assert.ok(Math.abs(ex - x) <= 2, `${line.text} x: ${ex} ≈ ${x}`);
    assert.ok(Math.abs(ey - baseline) <= 2, `${line.text} 내려선: ${ey} ≈ ${baseline}`);
    assert.ok(ex >= x - 2 && ex <= x + w + 2 && ey >= bottom - 2 && ey <= bottom + h + 2, `${line.text} 상자 안`);
  }
});

test('줄이 없는 쪽만 있으면 글꼴이 아예 없다', async () => {
  const out = await jpegsToPdf([bytes(PORTRAIT), bytes(LANDSCAPE)]);
  const raw = Buffer.from(out).toString('latin1');
  assert.ok(!raw.includes('/Font'), '줄이 없으면 /Font도 없어야 한다');
  assert.ok(!raw.includes('Identity-H') && !raw.includes('ToUnicode'), '글자 층 흔적도 없어야 한다');
});

test('줄이 있는 쪽에만 글꼴이 실린다', async () => {
  const out = await jpegsToPdf([{ jpeg: bytes(PORTRAIT), lines: LINES_1 }, bytes(LANDSCAPE)]);
  const pages = (await PDFDocument.load(out)).getPages();
  const fontOf = (page) => {
    const resources = page.node.lookupMaybe(PDFName.of('Resources'), PDFDict);
    if (!resources) return undefined;
    const font = resources.lookupMaybe(PDFName.of('Font'), PDFDict);
    return font && font.keys().length > 0 ? font : undefined;
  };
  assert.ok(fontOf(pages[0]), '줄이 있는 쪽: 글꼴 자원이 있다');
  assert.ok(!fontOf(pages[1]), '줄이 없는 쪽: 글꼴 자원이 없다');
});

// --- 글꼴 정합성과 비 BMP 글자 ---

async function glyphlessParts(out) {
  const { decodePDFRawStream, PDFArray } = await import('pdf-lib');
  const doc = await PDFDocument.load(out);
  const fonts = doc.getPage(0).node.Resources().lookup(PDFName.of('Font'), PDFDict);
  const type0 = doc.context.lookup(fonts.get(PDFName.of('DwOcr')), PDFDict);
  const cid = doc.context.lookup(type0.lookup(PDFName.of('DescendantFonts'), PDFArray).get(0), PDFDict);
  const fd = doc.context.lookup(cid.get(PDFName.of('FontDescriptor')), PDFDict);
  const ttf = decodePDFRawStream(doc.context.lookup(fd.get(PDFName.of('FontFile2')))).decode();
  const cmap = new TextDecoder().decode(decodePDFRawStream(doc.context.lookup(type0.get(PDFName.of('ToUnicode')))).decode());
  return { ttf, cmap };
}

const sum32 = (b) => {
  let s = 0;
  for (let i = 0; i < b.length; i += 4) s = (s + (((b[i] << 24) | ((b[i + 1] ?? 0) << 16) | ((b[i + 2] ?? 0) << 8) | (b[i + 3] ?? 0)) >>> 0)) >>> 0;
  return s;
};

test('글꼴: ToUnicode에 코드 공간이 있고, TrueType 체크섬이 규약대로다', async () => {
  const out = await jpegsToPdf([{ jpeg: bytes(PORTRAIT), lines: LINES_1 }]);
  const { ttf, cmap } = await glyphlessParts(out);
  assert.match(cmap, /1 begincodespacerange\s*<0000> <FFFF>\s*endcodespacerange/);
  assert.ok(cmap.indexOf('begincodespacerange') < cmap.indexOf('beginbfrange'), '코드 공간이 bfrange보다 앞');
  const dv = new DataView(ttf.buffer, ttf.byteOffset, ttf.byteLength);
  assert.equal(sum32(ttf), 0xb1b0afba, '글꼴 전체 체크섬 = 0xB1B0AFBA');
  const n = dv.getUint16(4);
  for (let i = 0; i < n; i++) {
    const at = 12 + 16 * i;
    const tag = String.fromCharCode(...ttf.subarray(at, at + 4));
    const [want, off, len] = [dv.getUint32(at + 4), dv.getUint32(at + 8), dv.getUint32(at + 12)];
    const table = ttf.slice(off, off + len);
    if (tag === 'head') table.fill(0, 8, 12); // 표 체크섬은 checkSumAdjustment 0으로 잰다
    assert.equal(sum32(table), want, `${tag} 표 체크섬`);
  }
});

test('글자 층: 같은 상위 서로게트를 쓰는 비 BMP 글자도 각자 나온다', async () => {
  const lines = [
    { text: '😀😁', x: 0.1, y: 0.1, w: 0.2, h: 0.05 },
    { text: '𠮷𠮹', x: 0.1, y: 0.3, w: 0.2, h: 0.05 },
    { text: '😀 끝', x: 0.1, y: 0.5, w: 0.2, h: 0.05 },
  ];
  const out = await jpegsToPdf([{ jpeg: bytes(PORTRAIT), lines }]);
  const [t] = await pdfjsTexts(out, [1]);
  assert.ok(t.includes('😀😁'), JSON.stringify(t));
  assert.ok(t.includes('𠮷𠮹'), JSON.stringify(t));
  assert.ok(t.includes('😀 끝'), JSON.stringify(t));
  const missing = spawnSync('pdftotext', ['-v'], { stdio: 'ignore' }).error;
  if (missing) return;
  const { mkdtempSync, writeFileSync, rmSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const dir = mkdtempSync(join(tmpdir(), 'scan-pdf-'));
  try {
    writeFileSync(join(dir, 's.pdf'), out);
    const res = spawnSync('pdftotext', ['-enc', 'UTF-8', join(dir, 's.pdf'), '-'], { encoding: 'utf8' });
    assert.ok(res.stdout.includes('😀😁') && res.stdout.includes('𠮷𠮹'), JSON.stringify(res.stdout));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('글자 층: 짝 잃은 서로게트는 다음 글자를 삼키지 않고 U+FFFD가 된다', async () => {
  const lines = [{ text: 'a\ud800b', x: 0.1, y: 0.1, w: 0.2, h: 0.05 }, { text: 'c\udc00d', x: 0.1, y: 0.3, w: 0.2, h: 0.05 }];
  const out = await jpegsToPdf([{ jpeg: bytes(PORTRAIT), lines }]);
  const [t] = await pdfjsTexts(out, [1]);
  assert.ok(t.includes('a�b') && t.includes('c�d'), JSON.stringify(t));
});

test('글자 층: 그리기 연산이 q…Q로 감싸여 글자 상태가 새지 않는다', async () => {
  const out = await jpegsToPdf([{ jpeg: bytes(PORTRAIT), lines: LINES_2 }]);
  const doc = await PDFDocument.load(out);
  const { decodePDFRawStream, PDFArray } = await import('pdf-lib');
  const contents = doc.getPage(0).node.Contents();
  const streams = contents instanceof PDFArray ? contents.asArray().map((r) => doc.context.lookup(r)) : [contents];
  const text = streams.map((s) => new TextDecoder().decode(decodePDFRawStream(s).decode())).join('\n');
  assert.ok(/\bq\s+BT[\s\S]*ET\s+Q\s*$/.test(text.trim()), text.slice(-200));
});
