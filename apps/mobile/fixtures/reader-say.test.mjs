// 읽어 주기 시험: 블록 → 읽을 단위(순서·문구)와 긴 글 나누기(순수 함수). 화면·가짜 다리 흐름은 e2e-tools.mjs가 본다.
// 사용: cd apps/mobile && node --test fixtures/reader-say.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const M = await import(join(app, 'src/reader-model.ts'));

const cell = (row, col, text, rowSpan = 1, colSpan = 1) => ({ row, col, rowSpan, colSpan, text });
const para = (ord, text) => ({ kind: 'para', ord, text, scale: 1, bold: false, align: 'left' });
const table = (ord, rows, cols, cells) => ({ kind: 'table', ord, rows, cols, cells });
const unitCount = (html) => (html.match(/ data-u[ >]/g) ?? []).length;

test('문단은 순서대로 읽고, 빈 문단·그림은 건너뛴다', () => {
  const { html, say } = M.blocksRender([para(0, '가정통신문'), para(1, '   '), { kind: 'image', ord: 2, src: 'blob:x' }, para(3, '첫째 줄\n둘째  줄')]);
  assert.deepEqual(say, ['가정통신문', '첫째 줄 둘째 줄']);
  assert.equal(unitCount(html), say.length);
});

test('줄 목록 표는 "라벨, 값" 순으로, 빈 값은 "비어 있음"', () => {
  const t = table(0, 2, 4, [cell(0, 0, '성명'), cell(0, 1, '김하늘'), cell(0, 2, '학년'), cell(0, 3, ''), cell(1, 0, '연락처'), cell(1, 1, '010-1234-5678'), cell(1, 2, ''), cell(1, 3, '')]);
  assert.equal(M.tableMode(t), 'list');
  const { html, say } = M.blocksRender([t]);
  assert.deepEqual(say, ['성명, 김하늘', '학년, 비어 있음', '연락처, 010-1234-5678']);
  assert.equal(unitCount(html), 3);
});

test('묶음 이름·한 칸 줄도 단위가 되고 순서는 화면 순서', () => {
  const t = table(0, 3, 3, [cell(0, 0, '보호자', 2, 1), cell(0, 1, '이름'), cell(0, 2, '박보호'), cell(1, 0, '관계'), cell(1, 1, '모'), cell(2, 0, '아래 내용에 동의합니다', 1, 3)]);
  const { html, say } = M.blocksRender([t]);
  assert.deepEqual(say.slice(0, 2), ['보호자', '이름, 박보호']);
  assert.equal(say.at(-1), '아래 내용에 동의합니다');
  assert.equal(unitCount(html), say.length);
});

test('머리 있는 긴 목록은 카드 하나가 한 단위(제목. 머리, 값)', () => {
  const cells = [cell(0, 0, '이름'), cell(0, 1, '반'), cell(0, 2, '번호')];
  [['가', '1', '3'], ['나', '2', ''], ['다', '3', '5'], ['라', '1', '7']].forEach((r, i) => r.forEach((t, c) => cells.push(cell(i + 1, c, t))));
  const t = table(0, 5, 3, cells);
  assert.equal(M.tableMode(t), 'header');
  const { html, say } = M.blocksRender([t]);
  assert.equal(say.length, 4);
  assert.equal(say[0], '가. 반, 1. 번호, 3');
  assert.equal(say[1], '나. 반, 2. 번호, 비어 있음');
  assert.equal(unitCount(html), 4);
});

test('가로 카드 표는 행 단위로 칸을 쉼표로 이어 읽는다', () => {
  const t = table(0, 2, 5, ['가', '나', '다', '라', '마'].map((x, i) => cell(0, i, x)).concat(['1', '', '3', '4', '5'].map((x, i) => cell(1, i, x))));
  assert.equal(M.tableMode(t), 'wide');
  const { html, say } = M.blocksRender([t]);
  assert.deepEqual(say, ['가, 나, 다, 라, 마', '1, 3, 4, 5']);
  assert.equal(unitCount(html), 2);
});

test('한 칸짜리 표(상자)와 글 없는 표', () => {
  const { say } = M.blocksRender([table(0, 1, 1, [cell(0, 0, '안내 상자')]), table(1, 2, 2, [cell(0, 0, ''), cell(0, 1, ''), cell(1, 0, ''), cell(1, 1, '')])]);
  assert.deepEqual(say, ['안내 상자']);
});

test('단위 개수는 블록 섞어 놓아도 HTML의 data-u와 늘 같다', () => {
  const blocks = [para(0, '제목'), table(1, 2, 2, [cell(0, 0, 'a'), cell(0, 1, ''), cell(1, 0, ''), cell(1, 1, 'd')]), para(2, '끝')];
  const { html, say } = M.blocksRender(blocks);
  assert.equal(unitCount(html), say.length);
  assert.equal(M.blocksHtml(blocks).replace(/ data-u/g, ''), html.replace(/ data-u/g, '')); // 읽기 표식 말고는 같은 화면
});

test('긴 글은 문장 끝에서 나누고 이어 붙이면 원문과 같다', () => {
  const long = Array.from({ length: 40 }, (_, i) => `${i + 1}번째 문장입니다.`).join(' ');
  const parts = M.splitSay(long, 120);
  assert.ok(parts.length > 3 && parts.every((p) => p.length <= 120));
  assert.equal(parts.join(' ').replace(/\s+/g, ' '), long);
  assert.deepEqual(M.splitSay('짧은 글'), ['짧은 글']);
  assert.ok(M.splitSay('가'.repeat(1500), 600).every((p) => p.length <= 600));
});
