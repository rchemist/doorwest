// 홈 화면의 순수 계산(화면·네이티브와 떨어진 부분): 형식 묶음, 거르기, 날짜 묶기, 상대 시간,
// 기본 앱 상태 읽기. 문구는 여기서 만들지 않는다(home.ts가 t()로 옮긴다).

export interface HomeRecord {
  id: string;
  path: string;
  name: string;
  kind: string;
  openedAt: number;
  savedAt: number | null;
}

/** 거르기 칸. */
export type FormatFilter = 'all' | 'hwp' | 'docx' | 'xlsx' | 'pptx' | 'pdf';
export const FORMAT_FILTERS: readonly FormatFilter[] = ['all', 'hwp', 'docx', 'xlsx', 'pptx', 'pdf'];

/** 카드 색 띠와 거르기가 보는 형식 묶음(hwpx는 hwp, odt는 docx 같은 식). 모르는 형식은 null. */
export function formatOf(kind: string): Exclude<FormatFilter, 'all'> | null {
  switch (kind) {
    case 'hwp':
    case 'hwpx':
      return 'hwp';
    case 'docx':
    case 'doc':
    case 'odt':
      return 'docx';
    case 'xlsx':
    case 'xls':
    case 'ods':
      return 'xlsx';
    case 'pptx':
    case 'ppt':
    case 'odp':
      return 'pptx';
    case 'pdf':
      return 'pdf';
    default:
      return null;
  }
}

/** 카드의 형식 글자(HWPX·DOCX …). */
export const kindLabel = (kind: string): string => (kind === 'other' ? '···' : kind.toUpperCase());

/** 가로로 넓은 종이(슬라이드)로 그리는 형식인가. */
export const isLandscape = (kind: string): boolean => formatOf(kind) === 'pptx';

/** 문서 시각: 저장한 때가 있으면 그것, 없으면 연 때. */
export const stamp = (rec: HomeRecord): number => rec.savedAt ?? rec.openedAt;

/** 형식 거르기와 이름 찾기(대소문자·앞뒤 공백 무시, 이름 안 어디든). */
export function filterRecents(records: readonly HomeRecord[], format: FormatFilter, query: string): HomeRecord[] {
  const q = query.trim().toLowerCase();
  return records.filter(
    (rec) => (format === 'all' || formatOf(rec.kind) === format) && (q === '' || rec.name.toLowerCase().includes(q)),
  );
}

export type DayGroup = 'today' | 'yesterday' | 'week' | 'older';
export const GROUP_ORDER: readonly DayGroup[] = ['today', 'yesterday', 'week', 'older'];

const startOfDay = (ms: number): number => {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
};

/** 오늘·어제·이번 주(최근 7일 안)·이전. 미래 시각은 오늘로 본다. */
export function groupOf(ms: number, now: number): DayGroup {
  const days = Math.round((startOfDay(now) - startOfDay(ms)) / 86_400_000);
  if (days <= 0) return 'today';
  if (days === 1) return 'yesterday';
  if (days < 7) return 'week';
  return 'older';
}

/** 최근 순으로 정렬해 날짜 묶음으로 나눈다. 빈 묶음은 뺀다. */
export function groupRecents(
  records: readonly HomeRecord[],
  now: number,
): Array<{ group: DayGroup; records: HomeRecord[] }> {
  const sorted = [...records].sort((a, b) => stamp(b) - stamp(a));
  const out: Array<{ group: DayGroup; records: HomeRecord[] }> = [];
  for (const group of GROUP_ORDER) {
    const inGroup = sorted.filter((rec) => groupOf(stamp(rec), now) === group);
    if (inGroup.length) out.push({ group, records: inGroup });
  }
  return out;
}

/** 처음에 보이는 개수를 넘으면 "모두 보기"로 펼친다. */
export function visibleCount<T>(items: readonly T[], expanded: boolean, limit: number): T[] {
  return expanded ? [...items] : items.slice(0, limit);
}

export type Relative =
  | { unit: 'now' }
  | { unit: 'minutes'; n: number }
  | { unit: 'hours'; n: number }
  | { unit: 'time'; hour: number; minute: number } // 오늘 낮: 시각으로
  | { unit: 'yesterday' }
  | { unit: 'days'; n: number }
  | { unit: 'date'; month: number; day: number };

/** 지난 시각을 말로 옮기기 전의 구조. 1분 미만은 방금, 1시간 미만은 n분 전, 오늘이면 n시간 전, 어제, 7일 안은 n일 전. */
export function relativeTime(then: number, now: number): Relative {
  const diff = now - then;
  if (diff < 60_000) return { unit: 'now' };
  if (diff < 3_600_000) return { unit: 'minutes', n: Math.floor(diff / 60_000) };
  const days = Math.round((startOfDay(now) - startOfDay(then)) / 86_400_000);
  if (days <= 0) return { unit: 'hours', n: Math.floor(diff / 3_600_000) };
  if (days === 1) return { unit: 'yesterday' };
  if (days < 7) return { unit: 'days', n: days };
  const d = new Date(then);
  return { unit: 'date', month: d.getMonth() + 1, day: d.getDate() };
}

/** 카드 아래 시각: 오늘은 시각, 그 밖은 상대 표현. */
export function cardTime(then: number, now: number): Relative {
  if (groupOf(then, now) === 'today') {
    const d = new Date(then);
    return { unit: 'time', hour: d.getHours(), minute: d.getMinutes() };
  }
  return relativeTime(then, now);
}

export interface HandlerStatus {
  hwp: string | null;
  hwpx: string | null;
  own: string;
}

/** 두 확장자를 모두 이 앱이 여는가(번들 아이디는 대소문자를 가리지 않는다). 모르면 아니라고 본다. */
export function isDefaultHandler(status: HandlerStatus | null | undefined): boolean {
  if (!status || !status.own) return false;
  const own = status.own.toLowerCase();
  return [status.hwp, status.hwpx].every((id) => (id ?? '').toLowerCase() === own);
}

/** 기본 앱 안내를 보일지: 이미 이 앱이면 숨긴다. 상태를 못 읽었으면(null) 숨긴다. */
export function showDefaultHandlerOffer(status: HandlerStatus | null | undefined): boolean {
  return status != null && status.own !== '' && !isDefaultHandler(status);
}
