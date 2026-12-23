// 보낼 때 파일 이름 정리 — 순수 이름 모듈 단위 테스트.
// 실행: apps/mobile 에서 `node --test fixtures/filename.test.mjs`
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { tidyName, suggestSendName } from '../src/filename.ts';

// — 요구 사례 (브리프 지정) —

test('붙임 꼬리표와 (양식)을 걷고 사람 이름을 붙인다', () => {
  assert.equal(
    suggestSendName('[붙임2] 교외체험학습 신청서(양식).hwp', { edited: true, person: '김하늘' }),
    '교외체험학습 신청서_김하늘.hwp',
  );
});

test('ext 옵션으로 확장자를 바꿔 제안한다', () => {
  assert.equal(
    suggestSendName('[붙임2] 교외체험학습 신청서(양식).hwp', { edited: true, person: '김하늘', ext: 'pdf' }),
    '교외체험학습 신청서_김하늘.pdf',
  );
});

test('이름에 사람 이름이 이미 들어 있으면 다시 붙이지 않는다', () => {
  assert.equal(suggestSendName('신청서_김하늘.hwp', { edited: true, person: '김하늘' }), '신청서_김하늘.hwp');
});

test('고치지 않은 문서는 이름을 그대로 둔다', () => {
  assert.equal(suggestSendName('[붙임2] 신청서(양식).hwp', { edited: false }), '[붙임2] 신청서(양식).hwp');
});

test('- 복사본 (n) 꼬리를 걷는다', () => {
  assert.equal(tidyName('개인정보 동의서 - 복사본 (3).pdf'), '개인정보 동의서.pdf');
});

test('숫자 8자리 날짜 꼬리를 걷는다', () => {
  assert.equal(tidyName('가정통신문_20261124.hwp'), '가정통신문.hwp');
});

test('군더더기 없는 이름은 그대로 둔다', () => {
  assert.equal(tidyName('2학기 방과후 신청서.hwpx'), '2학기 방과후 신청서.hwpx');
});

test('걷고 나면 비는 이름은 원래 이름을 돌려준다', () => {
  assert.equal(tidyName('(양식).hwp'), '(양식).hwp');
});

// — tidyName: 앞머리·괄호 꼬리표 —

test('붙어 있는 앞 꼬리표를 죄다 걷는다', () => {
  assert.equal(tidyName('[붙임1][붙임 2] 성적증명서.pdf'), '성적증명서.pdf');
});

test('【서식】 앞머리를 걷는다', () => {
  assert.equal(tidyName('【서식】 개인정보 수집 동의서.hwpx'), '개인정보 수집 동의서.hwpx');
});

test('이름 중간의 (별지 …)를 걷는다', () => {
  assert.equal(tidyName('등록금 납부 동의서(별지 제3호).hwp'), '등록금 납부 동의서.hwp');
});

// — tidyName: 양식·서식·복사본 —

test('_양식 꼬리를 걷는다', () => {
  assert.equal(tidyName('체험학습 신청서_양식.hwp'), '체험학습 신청서.hwp');
});

test('제목 속의 양식(양식장)은 건드리지 않는다', () => {
  assert.equal(tidyName('양식장 대여 신청서.hwp'), '양식장 대여 신청서.hwp');
});

test("끝의 ' copy'를 걷는다", () => {
  assert.equal(tidyName('카피 문서 copy.docx'), '카피 문서.docx');
});

test("앞머리 'Copy of '를 걷는다", () => {
  assert.equal(tidyName('Copy of 서약서.pdf'), '서약서.pdf');
});

test('_사본 꼬리를 걷는다', () => {
  assert.equal(tidyName('동의서_사본.hwp'), '동의서.hwp');
});

// — tidyName: 번호·날짜 꼬리 —

test('끝의 (1) 중복 번호를 걷는다', () => {
  assert.equal(tidyName('신청서(1).hwp'), '신청서.hwp');
});

test('괄호 없는 번호 꼬리는 의미가 있으므로 둔다', () => {
  assert.equal(tidyName('가정통신문 2.hwp'), '가정통신문 2.hwp');
});

test('(2026.11.24) 날짜 꼬리를 걷는다', () => {
  assert.equal(tidyName('등원확인 (2026.11.24).hwp'), '등원확인.hwp');
});

test('-2026-11-24 날짜 꼬리를 걷는다', () => {
  assert.equal(tidyName('회의록-2026-11-24.hwp'), '회의록.hwp');
});

test('날짜가 아닌 숫자 꼬리(_123456)는 둔다', () => {
  assert.equal(tidyName('제품_123456.hwp'), '제품_123456.hwp');
});

// — suggestSendName —

test('사람 이름이 비면 접미를 붙이지 않는다', () => {
  assert.equal(suggestSendName('급식 신청서.hwp', { edited: true, person: '' }), '급식 신청서.hwp');
});

test('고치지 않았어도 ext 옵션만 확장자를 교체한다', () => {
  assert.equal(suggestSendName('안내문.hwp', { edited: false, ext: 'pdf' }), '안내문.pdf');
});

test('고쳤으면 정돈하고 사람 이름과 ext를 붙인다', () => {
  assert.equal(suggestSendName('[서식1] 안내문(양식).hwp', { edited: true, person: '김하늘', ext: 'pdf' }), '안내문_김하늘.pdf');
});

test('파일 이름에 못 쓰는 글자는 _로 바꾼다', () => {
  assert.equal(suggestSendName('질의: 회신? (1).hwp', { edited: true, person: null }), '질의_ 회신_.hwp');
});

test('제안한 이름을 다시 제안해도 같다(되돌림)', () => {
  const once = suggestSendName('[붙임2] 교외체험학습 신청서(양식).hwp', { edited: true, person: '김하늘' });
  assert.equal(suggestSendName(once, { edited: true, person: '김하늘' }), once);
});
