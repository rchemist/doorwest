// AI에게 넘기기 순수 함수(ai-handoff.ts) 시험. 번호는 모두 가짜(검증 숫자만 맞춘 합성 값)다.
// 사용: cd apps/mobile && node --test fixtures/ai-handoff.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const H = await import(join(app, 'src/ai-handoff.ts'));

const RAW = '안내문 주민번호 900101-1234568 끝 국민은행 계좌 123456-04-123456 문의 010-1234-5678';

test('질문 세 개가 모두 들어가고 미리보기=복사 글(한 변수)이다', () => {
  assert.deepEqual(H.AI_QUESTIONS.map((q) => q.label), ['세 줄로 요약', '기한·준비물 알려줘', '이 서류 어떻게 채우나요']);
  const texts = H.AI_QUESTIONS.map((q) => H.buildHandoff(q.id, RAW).text);
  assert.equal(new Set(texts).size, 3); // 고르면 미리 보기 글이 바뀐다
  for (const q of H.AI_QUESTIONS) {
    const h = H.buildHandoff(q.id, RAW);
    assert.ok(h.text.startsWith(q.text), q.id); // 질문 문장 + 구분선 + 문서 글
    assert.ok(h.text.includes('---'), q.id);
  }
});

test('주민번호가 글에 남지 않고(원문 없음) 가린 곳을 센다', () => {
  const h = H.buildHandoff('summary', RAW);
  assert.ok(!h.text.includes('900101-1234568'), '주민번호 원문이 없어야 한다');
  assert.ok(!h.text.includes('123456-04-123456'), '계좌번호 원문이 없어야 한다');
  assert.ok(h.text.includes('900101-1******'), '가린 모양이 있어야 한다');
  assert.ok(h.text.includes('010-1234-5678'), '전화번호는 그대로 둔다');
  assert.equal(h.count, 2);
  assert.equal(H.maskForHandoff('번호 없음').count, 0);
});

test('긴 글은 앞에서부터 자르고 생략 한 줄을 붙인다', () => {
  const long = `${'가'.repeat(H.AI_HANDOFF_LIMIT + 100)} 900101-1234568`;
  const h = H.buildHandoff('deadline', long);
  assert.ok(h.text.endsWith('(뒤는 길어서 생략)'), '끝에 생략 한 줄');
  const body = h.text.slice(h.text.indexOf('---') + 4);
  assert.ok(body.length <= H.AI_HANDOFF_LIMIT + 1 + '(뒤는 길어서 생략)'.length);
  assert.ok(!h.text.includes('900101-1234568'), '잘린 뒤에도 원문 없음');
  const short = H.buildHandoff('howto', '짧은 글');
  assert.ok(!short.text.includes('생략'), '짧은 글은 자르지 않는다');
  assert.ok(short.text.endsWith('짧은 글'));
});
