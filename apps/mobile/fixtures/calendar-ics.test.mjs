// 캘린더 일정 글(calendar-ics.ts) 시험. 사용: cd apps/mobile && node --test fixtures/calendar-ics.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { eventTitle, icsOf, icsName, EVENT_NOTE } = await import(join(app, 'src/calendar-ics.ts'));

test('제목은 확장자를 뗀 문서 이름', () => {
  assert.equal(eventTitle('가정통신문_체험학습.hwp'), '가정통신문_체험학습');
  assert.equal(eventTitle('a.b.pdf'), 'a.b');
  assert.equal(eventTitle('.pdf'), '제출 기한');
});

test('종일 일정: 시작은 그 날, 끝은 다음 날(월·연 경계 포함)', () => {
  const a = icsOf('신청서', '2026-12-05', EVENT_NOTE, new Date('2026-11-24T00:00:00Z'));
  assert.match(a, /DTSTART;VALUE=DATE:20261205\r\n/);
  assert.match(a, /DTEND;VALUE=DATE:20261206\r\n/);
  assert.match(a, /SUMMARY:신청서\r\n/);
  assert.match(a, /DESCRIPTION:도어웨스트에서 찾은 제출 기한\r\n/);
  assert.match(a, /DTSTAMP:20261124T000000Z\r\n/);
  const b = icsOf('x', '2026-12-31', '');
  assert.match(b, /DTEND;VALUE=DATE:20270101\r\n/);
  assert.ok(a.startsWith('BEGIN:VCALENDAR\r\n') && a.endsWith('END:VCALENDAR\r\n'));
});

test('쉼표·세미콜론·줄바꿈은 이스케이프한다', () => {
  assert.match(icsOf('가, 나; 다\n라', '2026-12-05', ''), /SUMMARY:가\\, 나\\; 다\\n라\r\n/);
});

test('파일 이름에서 금지 글자를 뺀다', () => {
  assert.equal(icsName('a/b:c'), 'a_b_c.ics');
  assert.equal(icsName(''), '제출 기한.ics');
});
