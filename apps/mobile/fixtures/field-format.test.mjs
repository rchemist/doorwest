// 칸 값 모양(field-format.ts) 시험. 사용: cd apps/mobile && node --test fixtures/field-format.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { formatFieldValue } = await import(join(app, 'src/field-format.ts'));

test('숫자만인 휴대전화는 하이픈 꼴로', () => {
  assert.equal(formatFieldValue('phone', '01012345678', 'ko'), '010-1234-5678');
  assert.equal(formatFieldValue('phone', '0111234567', 'ko'), '011-123-4567');
});

test('숫자만인 생년월일 8자리는 날짜 꼴로(한국어는 점, 그 밖은 ISO)', () => {
  assert.equal(formatFieldValue('birth', '19900305', 'ko'), '1990. 03. 05.');
  assert.equal(formatFieldValue('birth', '19900305', 'en-US'), '1990-03-05');
});

test('이미 꼴을 갖췄거나 날짜가 아니면 그대로', () => {
  assert.equal(formatFieldValue('phone', '010-1234-5678', 'ko'), '010-1234-5678');
  assert.equal(formatFieldValue('phone', '0212345678', 'ko'), '0212345678');
  assert.equal(formatFieldValue('birth', '19901345', 'ko'), '19901345');
  assert.equal(formatFieldValue('birth', '1990.3.5', 'ko'), '1990.3.5');
  assert.equal(formatFieldValue('name', '12345678', 'ko'), '12345678');
});
