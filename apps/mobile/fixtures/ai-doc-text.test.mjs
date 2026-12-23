// AI에게 보낼 문서 글(ai-doc-text.ts) 시험. 사용: cd apps/mobile && node --test fixtures/ai-doc-text.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { blocksToText, sourceText } = await import(join(app, 'src/ai-doc-text.ts'));

const para = (ord, text) => ({ kind: 'para', ord, text, scale: 1, bold: false, align: 'left' });
const cell = (row, col, text) => ({ row, col, rowSpan: 1, colSpan: 1, text });

test('문단의 띄어쓰기를 살리고 문단마다 줄을 바꾼다', () => {
  assert.equal(blocksToText([para(0, '가을 운동회 안내'), para(1, ''), para(2, '비가 오면 강당에서 합니다.')]),
    '가을 운동회 안내\n비가 오면 강당에서 합니다.');
});

test('표는 행마다 칸을 잇고 그림은 건너뛴다', () => {
  const table = { kind: 'table', ord: 3, rows: 2, cols: 2, cells: [cell(1, 1, '3학년'), cell(0, 0, '이름'), cell(1, 0, '김 하나'), cell(0, 1, '학년')] };
  assert.equal(blocksToText([table, { kind: 'image', ord: 4, src: '' }]), '이름 | 학년\n김 하나 | 3학년');
});

test('글자 한도를 넘으면 더 읽지 않는다', async () => {
  let calls = 0;
  const src = { count: 100, chunk: 10, extract: (f, to) => { calls++; return Array.from({ length: to - f }, (_, i) => para(f + i, 'x'.repeat(50))); }, pageOf: () => 0, ordOfPage: () => 0, dispose() {} };
  const text = await sourceText(src, 600, async () => {});
  assert.ok(calls < 10, `읽은 덩어리 ${calls}`);
  assert.ok(text.length > 600);
});
