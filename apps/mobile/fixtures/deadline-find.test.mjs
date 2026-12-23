// 제출 기한 찾기(deadline-find.ts) 시험. 사용: cd apps/mobile && node --test fixtures/deadline-find.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { findDeadlines, daysLeft, dLabel, dateLabel } = await import(join(app, 'src/deadline-find.ts'));
const today = { y: 2026, m: 11, d: 24 };
const isos = (t) => findDeadlines(t, today).map((f) => f.iso);

// 합성 가정통신문: 기한 말이 있는 날짜만 잡힌다.
const NOTICE = `2026학년도 체험학습 안내
- 체험학습 일시: 12월 10일(수) 오전 9시
- 참가 신청서는 12월 5일(토)까지 제출해 주세요.
- 문의: 02-123-4567`;

test('합성 가정통신문: "12월 5일(토)까지 제출"만 찾고 행사 날짜는 건너뛴다', () => {
  const r = findDeadlines(NOTICE, today);
  assert.deepEqual(r.map((f) => f.iso), ['2026-12-05']);
  assert.equal(r[0].text, '12월 5일');
  assert.equal(dateLabel(r[0].date, today), '12월 5일(토)');
});

test('날짜만 있고 기한 말이 없으면 아무것도 없다', () => {
  assert.deepEqual(isos('체험학습은 12월 10일(수) 오전 9시에 출발합니다.'), []);
});

test('표현 네 가지', () => {
  assert.deepEqual(isos('2026. 12. 5.까지 제출'), ['2026-12-05']);
  assert.deepEqual(isos('2026-12-05 마감'), ['2026-12-05']);
  assert.deepEqual(isos('12/5(금)까지'), ['2026-12-05']);
  assert.deepEqual(isos('회신 ~12.5.'), ['2026-12-05']);
  assert.deepEqual(isos('2026년 12월 5일까지'), ['2026-12-05']);
});

test('연도가 없으면 오늘 이후 가장 가까운 날(오늘 포함, 지났으면 내년)', () => {
  assert.deepEqual(isos('11월 24일까지 제출'), ['2026-11-24']);
  assert.deepEqual(isos('11월 23일까지 제출'), ['2027-11-23']);
  assert.deepEqual(isos('2월 29일까지 제출'), []); // 2027·2026 모두 29일이 없다
});

test('없는 날짜·전화번호·소수는 잡지 않는다', () => {
  assert.deepEqual(isos('13월 5일까지 제출'), []);
  assert.deepEqual(isos('02-123-4567로 제출'), []);
  assert.deepEqual(isos('비율 3.5.2 제출'), []);
});

test('기한 말이 30자 넘게 멀면 버린다', () => {
  assert.deepEqual(isos('12월 5일' + '가'.repeat(40) + '까지'), []);
  assert.deepEqual(isos('12월 5일' + '가'.repeat(20) + '까지'), ['2026-12-05']);
});

test('여러 개는 날짜 순, 같은 날짜는 하나', () => {
  assert.deepEqual(isos('서류는 12월 20일까지, 동의서는 12월 5일까지 제출. 12월 5일 마감'), ['2026-12-05', '2026-12-20']);
});

test('영어: 월 이름·서수·숫자 일-월-연, 모호하면 영어 기한 말 → 월/일/연', () => {
  assert.deepEqual(isos('Please submit the form by December 5, 2026.'), ['2026-12-05']);
  assert.deepEqual(isos('Due: Dec 5'), ['2026-12-05']);
  assert.deepEqual(isos('Submit by Dec. 5th 2026'), ['2026-12-05']);
  assert.deepEqual(isos('Return by 12/05/2026'), ['2026-12-05']);
  assert.deepEqual(isos('Deadline: 05/12/2026'), ['2026-05-12']); // 모호 + 영어 기한 말 → 미국식
  assert.equal(findDeadlines('Due: Dec 5', today)[0].cue, 'Due'); // cue는 찾은 말 그대로
});

test('독일어: bis·Frist·spätestens·Abgabe', () => {
  assert.deepEqual(isos('Abgabe bis 05.12.2026'), ['2026-12-05']);
  assert.deepEqual(isos('spätestens 5. Dezember'), ['2026-12-05']);
  assert.deepEqual(isos('Frist: 25/12/2026'), ['2026-12-25']); // 25 > 12 → 일이 25
});

test('프랑스어·스페인어·포르투갈어', () => {
  assert.deepEqual(isos('à rendre avant le 5 décembre 2026'), ['2026-12-05']);
  assert.deepEqual(isos('plazo hasta el 5 de diciembre de 2026'), ['2026-12-05']);
  assert.deepEqual(isos('entregar até 5 de dezembro'), ['2026-12-05']);
});

test('한자·베트남어 날짜, 모호하면 비영어 → 일/월', () => {
  assert.deepEqual(isos('12月5日まで提出'), ['2026-12-05']);
  assert.deepEqual(isos('请于2026年12月5日前提交'), ['2026-12-05']);
  assert.deepEqual(isos('Hạn nộp: ngày 5 tháng 12 năm 2026'), ['2026-12-05']);
  assert.deepEqual(isos('nộp trước ngày 05/12/2026'), ['2026-12-05']); // 비영어 기한 말 → 일/월/연
});

test('기한 말이 없으면 잡지 않는다(다국어)', () => {
  assert.deepEqual(isos('Founded on December 5, 2020 in Berlin'), []);
  assert.deepEqual(isos('The school was built in 1998'), []);
  assert.deepEqual(isos('bypass 12/5'), []); // by는 단어 경계라 bypass에 안 걸린다
});

test('남은 날수와 표시', () => {
  assert.equal(daysLeft({ y: 2026, m: 12, d: 5 }, today), 11);
  assert.equal(dLabel(11), 'D-11');
  assert.equal(dLabel(0), 'D-day');
  assert.equal(dLabel(-2), 'D+2');
  assert.equal(dateLabel({ y: 2026, m: 12, d: 5 }, today), '12월 5일(토)');
  assert.equal(dateLabel({ y: 2027, m: 1, d: 3 }, today), '2027년 1월 3일(일)');
});
