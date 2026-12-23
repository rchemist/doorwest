// PDF 찾기(pdf-find.ts) 시험: 글자 조각에서 검색어 자리를 쪽 좌표 사각형으로 돌려준다.
// 합성 조각과, pdf-lib로 만든 합성 PDF를 PDF.js로 읽어 찾는 경우를 본다.
// 사용: cd apps/mobile && node --test fixtures/pdf-find.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { findInSpans, searchPdf, searchPdfWhenReady } = await import(join(app, 'src/pdf-find.ts'));
const { PDFDocument, StandardFonts } = await import('pdf-lib');
const pdfjs = await import(join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));

// 조각: 글자당 폭 10, 바닥선 y, 높이 10.
const span = (str, left, y = 100) => ({ str, left, right: left + [...str].length * 10, y, h: 10 });

test('조각 안 글자 자리를 글자 폭 비율로 잡는다(한글만이면 글자 수 비율)', () => {
  const hits = findInSpans([span('신청서제출기한', 0)], '제출');
  assert.equal(hits.length, 1);
  assert.equal(hits[0].length, 1);
  assert.equal(hits[0][0].x, 30);
  assert.equal(hits[0][0].w, 20);
});

test('공백·영문은 한글보다 좁게 친다', () => {
  // "ab 가나": 폭 어림 0.55+0.55+0.3+1+1 = 3.4, 조각 폭 50 → "가"는 1.4/3.4*50 ≈ 20.6에서 시작
  const [[r]] = findInSpans([span('ab 가나', 0)], '가나');
  assert.ok(Math.abs(r.x - (1.4 / 3.4) * 50) < 0.01, `x=${r.x}`);
  assert.ok(Math.abs(r.w - (2 / 3.4) * 50) < 0.01, `w=${r.w}`);
});

test('대소문자와 공백을 가리지 않고, 여러 조각에 걸친 히트는 조각마다 사각형', () => {
  const spans = [span('홍', 0), span(' ', 10), span('길동', 20), span('Hong', 0, 200)];
  const a = findInSpans(spans, '홍길동');
  assert.equal(a.length, 1);
  assert.equal(a[0].length, 2);
  assert.equal(findInSpans(spans, '홍 길동').length, 1);
  assert.equal(findInSpans(spans, 'HONG').length, 1);
});

test('같은 글자가 여러 번이면 모두, 없거나 빈 검색어면 없음', () => {
  const spans = [span('가나가나가', 0)];
  assert.equal(findInSpans(spans, '가나').length, 2);
  assert.equal(findInSpans(spans, '다').length, 0);
  assert.equal(findInSpans(spans, '  ').length, 0);
});

test('PDF.js로 읽은 합성 PDF에서 쪽 번호와 위치를 찾는다', async () => {
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  doc.addPage([300, 400]).drawText('Nothing here', { x: 20, y: 300, size: 12, font });
  const p2 = doc.addPage([300, 400]);
  p2.drawText('Application deadline', { x: 20, y: 300, size: 12, font });
  p2.drawText('deadline again', { x: 20, y: 100, size: 12, font });
  const bytes = await doc.save();
  const task = pdfjs.getDocument({ data: bytes, useSystemFonts: false, verbosity: 0 });
  const pdf = await task.promise;
  try {
    const hits = await searchPdf(pdf, 'Deadline');
    assert.equal(hits.length, 2);
    assert.ok(hits.every((h) => h.page === 1));
    const [first] = hits[0].rects;
    // 첫 히트는 위쪽 줄(쪽 위에서 약 100pt), 글자 "Application " 뒤에서 시작한다.
    assert.ok(Math.abs(first.y + first.h / 2 - 100) < 10, `y=${first.y}`);
    assert.ok(first.x > 60 && first.x < 120, `x=${first.x}`);
    assert.equal((await searchPdf(pdf, 'missing')).length, 0);
  } finally {
    await task.destroy();
  }
});

// D1 회귀: 스윕에서 앱 내 찾기가 빈 결과를 낸 실제 합성 문서. 앱과 같은 searchPdf 경로로
// 조각 읽기·거르기·정규화·쪽 순회를 거쳐 히트가 나와야 한다(호스트에서는 났다).
async function openFixture(name) {
  const bytes = new Uint8Array(readFileSync(join(app, 'fixtures', name)));
  const task = pdfjs.getDocument({ data: bytes, useSystemFonts: false, verbosity: 0 });
  const pdf = await task.promise;
  return { pdf, close: () => task.destroy() };
}

test('실제 합성 PDF(pii-form.pdf)에서 RRN을 찾는다', async () => {
  const { pdf, close } = await openFixture('pii-form.pdf');
  try {
    const hits = await searchPdf(pdf, 'RRN');
    assert.equal(hits.length, 1);
    assert.equal(hits[0].page, 0);
    assert.ok(hits[0].rects.length > 0 && hits[0].rects[0].w > 0);
    assert.equal((await searchPdf(pdf, 'rrn')).length, 1, '대소문자를 가리지 않는다');
  } finally {
    await close();
  }
});

test('실제 합성 PDF(consent-nofield.pdf)에서 동의를 찾는다', async () => {
  const { pdf, close } = await openFixture('consent-nofield.pdf');
  try {
    const hits = await searchPdf(pdf, '동의');
    assert.ok(hits.length >= 1, '동의가 든 줄이 있다');
    assert.ok(hits.every((h) => h.page === 0));
    assert.equal((await searchPdf(pdf, '없는글자')).length, 0);
  } finally {
    await close();
  }
});

// D1 회귀: 여는 동안(pdf 미준비)에는 null 대신 기다리는 찾기를 돌려준다.
// 예전 길(search()가 null → find.ts 빈 결과)은 문서가 바뀌는 사이의 찾기를 "없음"으로 굳혔다.
const fakePdf = (text) => ({
  numPages: 1,
  async getPage() {
    return {
      getViewport() { return { convertToViewportPoint: (x, y) => [x, y] }; },
      async getTextContent() {
        return { items: [{ str: text, width: 10, height: 10, transform: [1, 0, 0, 1, 0, 0] }] };
      },
    };
  },
});

test('pdf가 늦게 준비돼도 기다렸다가 찾는다', async () => {
  const pdf = fakePdf('Guardian RRN 1');
  let calls = 0;
  const getPdf = () => (++calls < 3 ? null : pdf);
  const hits = await searchPdfWhenReady(getPdf, 'rrn', 5);
  assert.equal(calls, 3, '준비될 때까지 기다린다');
  assert.equal(hits.length, 1);
  assert.equal(hits[0].page, 0);
});

test('제한 안에 준비되지 않으면 빈 결과를 돌려준다', async () => {
  let calls = 0;
  const hits = await searchPdfWhenReady(() => { calls++; return null; }, 'rrn', 2);
  assert.equal(calls, 2);
  assert.equal(hits.length, 0);
});
