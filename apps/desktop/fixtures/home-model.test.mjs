// 홈 화면의 순수 계산: 날짜 묶기, 거르기, 상대 시간, 기본 앱 상태 읽기.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const m = await import('../src/home-model.ts');

const at = (y, mo, d, h = 12, mi = 0) => new Date(y, mo - 1, d, h, mi).getTime();
const NOW = at(2026, 12, 17, 15, 30);
const rec = (name, kind, when, extra = {}) => ({
  id: name,
  path: `/d/${name}`,
  name,
  kind,
  openedAt: when,
  savedAt: null,
  ...extra,
});

test('날짜 묶음은 달력 날짜로 가른다', () => {
  assert.equal(m.groupOf(at(2026, 12, 17, 0, 1), NOW), 'today');
  assert.equal(m.groupOf(at(2026, 12, 16, 23, 59), NOW), 'yesterday');
  assert.equal(m.groupOf(at(2026, 12, 11, 8), NOW), 'week');
  assert.equal(m.groupOf(at(2026, 12, 10, 8), NOW), 'older');
  assert.equal(m.groupOf(NOW + 5 * 3_600_000, NOW), 'today'); // 시계가 앞선 기록
});

test('묶기: 최근 순, 저장 시각 우선, 빈 묶음은 뺀다', () => {
  const list = [
    rec('옛', 'hwp', at(2026, 11, 1)),
    rec('어제', 'docx', at(2026, 12, 16, 9)),
    rec('아침', 'hwp', at(2026, 12, 17, 8), { savedAt: at(2026, 12, 17, 14) }),
    rec('낮', 'xlsx', at(2026, 12, 17, 11)),
  ];
  const groups = m.groupRecents(list, NOW);
  assert.deepEqual(groups.map((g) => g.group), ['today', 'yesterday', 'older']);
  assert.deepEqual(groups[0].records.map((r) => r.name), ['아침', '낮']);
});

test('형식 묶음과 거르기, 이름 찾기', () => {
  assert.equal(m.formatOf('hwpx'), 'hwp');
  assert.equal(m.formatOf('odt'), 'docx');
  assert.equal(m.formatOf('xls'), 'xlsx');
  assert.equal(m.formatOf('odp'), 'pptx');
  assert.equal(m.formatOf('other'), null);
  const list = [rec('제안서.hwpx', 'hwpx', 1), rec('Budget.XLSX', 'xlsx', 2), rec('발표.pptx', 'pptx', 3), rec('a.pdf', 'pdf', 4)];
  assert.deepEqual(m.filterRecents(list, 'all', '').length, 4);
  assert.deepEqual(m.filterRecents(list, 'hwp', '').map((r) => r.name), ['제안서.hwpx']);
  assert.deepEqual(m.filterRecents(list, 'all', '  budget ').map((r) => r.name), ['Budget.XLSX']);
  assert.deepEqual(m.filterRecents(list, 'xlsx', '제안'), []);
});

test('모두 보기 전에는 앞의 몇 개만', () => {
  assert.deepEqual(m.visibleCount([1, 2, 3, 4], false, 2), [1, 2]);
  assert.deepEqual(m.visibleCount([1, 2, 3, 4], true, 2), [1, 2, 3, 4]);
});

test('상대 시간', () => {
  assert.deepEqual(m.relativeTime(NOW - 30_000, NOW), { unit: 'now' });
  assert.deepEqual(m.relativeTime(NOW - 7 * 60_000, NOW), { unit: 'minutes', n: 7 });
  assert.deepEqual(m.relativeTime(NOW - 3 * 3_600_000, NOW), { unit: 'hours', n: 3 });
  assert.deepEqual(m.relativeTime(at(2026, 12, 16, 22), NOW), { unit: 'yesterday' });
  assert.deepEqual(m.relativeTime(at(2026, 12, 14, 9), NOW), { unit: 'days', n: 3 });
  assert.deepEqual(m.relativeTime(at(2026, 12, 1, 9), NOW), { unit: 'date', month: 12, day: 1 });
});

test('카드 시각: 오늘은 시각, 그 밖은 상대 표현', () => {
  assert.deepEqual(m.cardTime(at(2026, 12, 17, 9, 5), NOW), { unit: 'time', hour: 9, minute: 5 });
  assert.deepEqual(m.cardTime(at(2026, 12, 16, 9, 5), NOW), { unit: 'yesterday' });
});

test('기본 앱 상태: 두 확장자 모두 이 앱일 때만 이미 기본', () => {
  const own = 'io.rchemist.doorwest';
  assert.equal(m.isDefaultHandler({ hwp: own, hwpx: own, own }), true);
  assert.equal(m.isDefaultHandler({ hwp: 'IO.Rchemist.DoorWest', hwpx: own, own }), true);
  assert.equal(m.isDefaultHandler({ hwp: own, hwpx: 'com.other.app', own }), false);
  assert.equal(m.isDefaultHandler({ hwp: null, hwpx: null, own }), false);
  assert.equal(m.isDefaultHandler(null), false);
  assert.equal(m.showDefaultHandlerOffer({ hwp: 'com.other.app', hwpx: own, own }), true);
  assert.equal(m.showDefaultHandlerOffer({ hwp: own, hwpx: own, own }), false);
  assert.equal(m.showDefaultHandlerOffer(null), false); // 못 읽으면 보이지 않는다
  assert.equal(m.showDefaultHandlerOffer({ hwp: null, hwpx: null, own: '' }), false);
});
