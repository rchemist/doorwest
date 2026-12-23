// 캘린더 일정 글(.ics) 만들기: 기한을 OS 새 일정 화면으로 못 넘기는 환경에서 파일 공유로 대신할 때 쓴다.
// DOM·엔진과 무관한 순수 함수라 node 시험이 바로 읽는다.
import { t } from './i18n.ts';
// 앱이 만드는 일정 메모·제목·파일 이름이라 en 로케일에서는 영어로 만든다.
export const EVENT_NOTE = t("도어웨스트에서 찾은 제출 기한");

/** 일정 제목: 문서 이름에서 확장자를 뗀 것. 비면 "제출 기한". */
export const eventTitle = (name: string): string => name.replace(/\.[^./\\]+$/, '').trim() || t("제출 기한");

const esc = (s: string) => s.replace(/\\/g, '\\\\').replace(/;/g, '\\;').replace(/,/g, '\\,').replace(/\r?\n/g, '\\n');
const compact = (iso: string) => iso.replace(/-/g, '');
const stamp = (d: Date) => d.toISOString().replace(/[-:]/g, '').replace(/\.\d{3}/, '');

/** 종일 일정 하나짜리 .ics 글. iso는 "YYYY-MM-DD". 종일의 끝은 다음 날이다(DTEND는 포함하지 않는 날). */
export function icsOf(title: string, iso: string, note: string, now = new Date()): string {
  const [y, m, d] = iso.split('-').map(Number);
  const next = new Date(Date.UTC(y, m - 1, d + 1)).toISOString().slice(0, 10);
  const lines = [
    'BEGIN:VCALENDAR',
    'VERSION:2.0',
    'PRODID:-//DoorWest//Deadline//KO',
    'CALSCALE:GREGORIAN',
    'BEGIN:VEVENT',
    `UID:${compact(iso)}-${Math.abs(hash(title))}@doorwest`,
    `DTSTAMP:${stamp(now)}`,
    `DTSTART;VALUE=DATE:${compact(iso)}`,
    `DTEND;VALUE=DATE:${compact(next)}`,
    `SUMMARY:${esc(title)}`,
    `DESCRIPTION:${esc(note)}`,
    'END:VEVENT',
    'END:VCALENDAR',
  ];
  return lines.join('\r\n') + '\r\n';
}

function hash(s: string): number {
  let h = 0;
  for (const ch of s) h = (h * 31 + ch.codePointAt(0)!) | 0;
  return h;
}

/** 공유할 파일 이름: 금지 글자를 빼고 길이를 줄인다. */
export const icsName = (title: string): string => `${title.replace(/[\\/:*?"<>|\r\n]/g, '_').slice(0, 40).trim() || t("제출 기한")}.ics`;
