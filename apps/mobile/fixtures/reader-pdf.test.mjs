// 읽기 모드 시험: PDF.js 글자 조각 → 줄·문단(reader-pdf.ts). 합성 조각 배열이라 PDF.js 없이 node가 바로 읽는다.
// 화면(읽기 화면·베타 안내·그림 PDF 거부)은 headless E2E(e2e-tools.mjs)가 본다.
// 사용: cd apps/mobile && node --test fixtures/reader-pdf.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const P = await import(join(app, 'src/reader-pdf.ts'));

// 조각: PDF 쪽 좌표(y는 위로 커짐). 글자 높이 10, 글자 폭은 글자당 10으로 친다.
const piece = (str, x, y, h = 10) => ({ str, x, y, w: str.length * 10, h });
const PW = 600;

test('같은 줄의 조각은 가로 틈이 있을 때만 공백으로 이어진다', () => {
  const lines = P.groupLines([piece('안녕', 50, 700), piece('하세요', 70, 700), piece('여러분', 150, 700)]);
  assert.equal(lines.length, 1);
  assert.equal(lines[0].text, '안녕하세요 여러분');
});

test('세로로 한 줄 넘게 내려가면 새 줄, 공백뿐인 조각은 줄을 만들지 않는다', () => {
  const lines = P.groupLines([piece('첫 줄', 50, 700), piece(' ', 80, 700), piece('둘째 줄', 50, 686), piece(' ', 50, 660)]);
  assert.deepEqual(lines.map((l) => l.text), ['첫 줄', '둘째 줄']);
});

test('가로로 한참 되돌아가면(다단 이동) 같은 높이여도 새 줄', () => {
  const lines = P.groupLines([piece('왼쪽 단 끝 글자 많이', 50, 700), piece('오른쪽', 20, 700)]);
  assert.equal(lines.length, 2);
});

test('줄 → 문단: 줄 간격이 촘촘하고 앞 줄이 단 끝까지 차면 한 문단', () => {
  const full = 'x'.repeat(50); // 50글자 = 폭 500, 오른쪽 끝 550
  const pieces = [
    piece(full, 50, 700), piece(full, 50, 686), piece('끝 줄', 50, 672), // 같은 문단(마지막 줄은 짧게 끝남)
    piece(full, 50, 640), piece('둘째 문단 끝', 50, 626),               // 줄 간격이 벌어짐 → 새 문단
  ];
  const paras = P.groupParas(P.groupLines(pieces), PW);
  assert.equal(paras.length, 2);
  assert.equal(paras[0].text, `${full} ${full} 끝 줄`);
  assert.equal(paras[1].text, `${full} 둘째 문단 끝`);
});

test('짧게 끝난 줄 뒤는 간격이 촘촘해도 새 문단, 들여쓴 줄도 새 문단', () => {
  const full = 'x'.repeat(50);
  const a = P.groupParas(P.groupLines([piece(full, 50, 700), piece('짧은 줄', 50, 686), piece('다음 문단 시작', 50, 672)]), PW);
  assert.deepEqual(a.map((p) => p.text), [`${full} 짧은 줄`, '다음 문단 시작']);
  const b = P.groupParas(P.groupLines([piece(full, 50, 700), piece(full, 50, 686), piece(full, 70, 672)]), PW);
  assert.equal(b.length, 2); // 세 번째 줄이 들여씀
});

test('글자 크기가 크게 바뀌면 새 문단이고 제목은 배수가 커진다, 가운데 맞춤 한 줄 감지', () => {
  const full = 'x'.repeat(50);
  const pieces = [piece('안내문 제목', 270, 760, 20), piece(full, 50, 700), piece(full, 50, 686), piece('끝', 50, 672)];
  const blocks = P.groupPage(pieces, PW, 3);
  assert.equal(blocks.length, 2);
  assert.equal(blocks[0].ord, 3);
  assert.equal(blocks[0].align, 'center');
  assert.ok(blocks[0].scale > 1.5, `${blocks[0].scale}`);
  assert.equal(blocks[1].scale, 1);
  assert.equal(blocks[1].align, 'left');
});

test('글자 수 세기와 그림 PDF 판정(앞·가운데·끝 쪽에 글이 없으면)', async () => {
  assert.equal(P.charCount([piece(' 가 나 ', 0, 0)]), 2);
  const mk = (n, textPages = {}) => ({
    numPages: n,
    getPage: async (i) => ({ view: [0, 0, PW, 800], getTextContent: async () => ({ items: (textPages[i - 1] ?? []).map((p) => ({ str: p.str, width: p.w, height: p.h, transform: [1, 0, 0, p.h, p.x, p.y] })) }) }),
  });
  assert.equal(await P.isImageOnly(mk(5)), true);
  assert.equal(await P.isImageOnly(mk(5, { 2: [piece('보이는 글자 열두 개 이상입니다', 50, 700)] })), false); // 가운데 쪽
  assert.equal(await P.isImageOnly(mk(5, { 1: [piece('쪽', 50, 700)] })), true); // 글자가 너무 적다(번호 따위)
});

test('소스: 쪽 단위로 뽑고 쪽 번호가 정확하며 베타 안내가 있다', async () => {
  const items = (s, y) => [{ str: s, width: s.length * 10, height: 10, transform: [1, 0, 0, 10, 50, y] }];
  const pdf = { numPages: 3, getPage: async (i) => ({ view: [0, 0, PW, 800], getTextContent: async () => ({ items: i === 2 ? [] : items(`${i}쪽 본문 글자입니다`, 700) }) }) };
  const s = P.openPdfSource(pdf);
  assert.equal(s.count, 3);
  assert.equal(s.note, P.BETA_NOTE);
  assert.ok(s.chunk >= 1);
  const got = await s.extract(0, 3);
  assert.deepEqual(got.map((b) => [b.ord, b.text]), [[0, '1쪽 본문 글자입니다'], [2, '3쪽 본문 글자입니다']]);
  assert.equal(s.pageOf(2), 2);
  assert.equal(s.ordOfPage(1), 1);
  assert.equal(s.pageOf(99), 2);
});

test('못 읽는 쪽은 건너뛰고 계속한다', async () => {
  const pdf = { numPages: 2, getPage: async (i) => { if (i === 1) throw new Error('깨진 쪽'); return { getTextContent: async () => ({ items: [{ str: '둘째 쪽 글자', width: 60, height: 10, transform: [1, 0, 0, 10, 50, 700] }] }) }; } };
  const got = await P.openPdfSource(pdf).extract(0, 2);
  assert.deepEqual(got.map((b) => b.text), ['둘째 쪽 글자']);
});

test('공백을 제어 문자(U+0001)로 적은 PDF: 조각 글은 공백이 되어 띄어쓰기가 살아난다', () => {
  assert.equal(P.pieceText('\u0001'), ' ');
  assert.equal(P.pieceText('위험을\u0001피하기�'), '위험을 피하기  ');
  assert.equal(P.pieceText('A·B (2026년)'), 'A·B (2026년)', '보통 글자·문장부호는 그대로');
  const lines = P.groupLines(['위험을', '\u0001', '피하기'].map((s, i) => piece(P.pieceText(s), 50 + i * 30, 700)));
  assert.equal(lines[0].text, '위험을 피하기');
});

test('줄 간격이 넓은 PDF(1.85배)도 한 문단으로 묶고, 문단 사이(2.85배)는 나눈다', () => {
  const lines = [
    { text: '첫 줄은 단 끝까지 찬다', x0: 50, x1: 550, y: 700, h: 10 },
    { text: '둘째 줄', x0: 50, x1: 300, y: 681.5, h: 10 },
    { text: '다음 문단', x0: 50, x1: 550, y: 653, h: 10 },
  ];
  const paras = P.groupParas(lines, PW);
  assert.deepEqual(paras.map((p) => p.text), ['첫 줄은 단 끝까지 찬다 둘째 줄', '다음 문단']);
});
