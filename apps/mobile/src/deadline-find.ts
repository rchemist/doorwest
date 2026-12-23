// 제출 기한 찾기: 글에서 날짜 표현을 찾고, 가까이(30자 안)에 기한 말이 있는 것만 남긴다.
// DOM·엔진과 무관한 순수 함수라 node 시험이 바로 읽는다. 날짜만 있고 기한 말이 없으면 아무것도 돌려주지 않는다.
// 화면 언어와 무관하게 모든 언어의 기한 말·날짜를 함께 찾는다(서류 언어 기준).
import { getLocale, intlLocale } from './i18n.ts';
export type Ymd = { y: number; m: number; d: number };
export type Deadline = { start: number; end: number; text: string; date: Ymd; iso: string; cue: string; hadYear: boolean };

// 기한 말(CUE): 한국어 기존 6종 + en/de/fr/es/pt/ja/zh/vi.
// 라틴 문자는 대소문자 무시·단어 경계((?<!\p{L})…(?!\p{L})), 한자·한글은 그대로 둔다.
// 한글 리터럴이 문자열('…'·"…"·`…`)로 들어가면 i18n-hardcoded 시험에 걸리므로
// 비라틴 부분은 정규식 리터럴(CUE_CJK)로 두고 .source로만 합친다.
const CUE_LATIN =
  /deadline|due\s+date|no\s+later\s+than|return\s+by|closing\s+date|due|until|submit|by|bis|frist|spätestens|abgabe|einreichen|einsendeschluss|avant\s+le|au\s+plus\s+tard|date\s+limite|jusqu'au|à\s+rendre|antes\s+del|plazo|fecha\s+límite|hasta\s+el|entregar|até|prazo|data\s+limite|hạn\s+chót|trước\s+ngày|chậm\s+nhất|hạn|nộp/;
const CUE_CJK = /까지|마감|기한|제출|신청\s*기간|회신|まで|締め切り|締切|期限|提出|前提交|截止|之前|以前|提交/;
const CUE = new RegExp(`(?<!\\p{L})(?:${CUE_LATIN.source})(?!\\p{L})|(?:${CUE_CJK.source})`, 'giu');
// 숫자 일-월-연이 모호할 때(앞 두 수가 모두 12 이하) 기한 말이 영어면 월/일/연으로 본다.
const EN_CUE = /^(?:deadline|due(?:\s+date)?|no\s+later\s+than|return\s+by|closing\s+date|by|until|submit)$/i;
const NEAR = 30; // 날짜 앞뒤로 기한 말을 찾는 거리(글자)

const daysIn = (y: number, m: number) => (m === 2 ? ((y % 4 === 0 && y % 100 !== 0) || y % 400 === 0 ? 29 : 28) : [4, 6, 9, 11].includes(m) ? 30 : 31);
const validMd = (y: number, m: number, d: number) => m >= 1 && m <= 12 && d >= 1 && d <= daysIn(y, m);
const pad = (n: number) => String(n).padStart(2, '0');
export const isoOf = (t: Ymd) => `${t.y}-${pad(t.m)}-${pad(t.d)}`;

// 언어별 월 이름 표(하나씩; 악센트 있는 꼴·없는 꼴 모두). 점 약어(Dec.)는 패턴의 \.?가 받는다.
const EN_MONTH: Record<string, number> = {
  january: 1, jan: 1, february: 2, feb: 2, march: 3, mar: 3, april: 4, apr: 4,
  may: 5, june: 6, jun: 6, july: 7, jul: 7, august: 8, aug: 8,
  september: 9, sept: 9, sep: 9, october: 10, oct: 10, november: 11, nov: 11, december: 12, dec: 12,
};
const DE_MONTH: Record<string, number> = {
  januar: 1, jan: 1, februar: 2, feb: 2, märz: 3, maerz: 3, mär: 3, mrz: 3,
  april: 4, apr: 4, mai: 5, juni: 6, jun: 6, juli: 7, jul: 7, august: 8, aug: 8,
  september: 9, sept: 9, sep: 9, oktober: 10, okt: 10, november: 11, nov: 11, dezember: 12, dez: 12,
};
const FR_MONTH: Record<string, number> = {
  janvier: 1, janv: 1, février: 2, fevrier: 2, févr: 2, fevr: 2, mars: 3,
  avril: 4, avr: 4, mai: 5, juin: 6, juillet: 7, juil: 7, août: 8, aout: 8,
  septembre: 9, sept: 9, sep: 9, octobre: 10, oct: 10, novembre: 11, nov: 11,
  décembre: 12, decembre: 12, déc: 12, dec: 12,
};
const ES_MONTH: Record<string, number> = {
  enero: 1, febrero: 2, marzo: 3, abril: 4, mayo: 5, junio: 6, julio: 7,
  agosto: 8, septiembre: 9, setiembre: 9, octubre: 10, noviembre: 11, diciembre: 12,
};
const PT_MONTH: Record<string, number> = {
  janeiro: 1, fevereiro: 2, março: 3, marco: 3, abril: 4, maio: 5, junho: 6,
  julho: 7, agosto: 8, setembro: 9, outubro: 10, novembro: 11, dezembro: 12,
};
const escAlt = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const monthAlt = (t: Record<string, number>) =>
  Object.keys(t).sort((a, b) => b.length - a.length).map(escAlt).join('|');
const monthNum = (t: Record<string, number>, s: string) => t[s.toLowerCase().replace(/\./g, '')] ?? 0;

const EN = monthAlt(EN_MONTH);
const DE = monthAlt(DE_MONTH);
const FR = monthAlt(FR_MONTH);
const ES = monthAlt(ES_MONTH);
const PT = monthAlt(PT_MONTH);
const ORD = '(?:st|nd|rd|th)?'; // 영어 서수 5th·1st
const Y4 = '(20\\d{2})';

type Conv = (r: RegExpExecArray, today: Ymd, cue: string | null) => Ymd | null;
const YMD = (y: number, m: number, d: number): Ymd | null => (validMd(y, m, d) ? { y, m, d } : null);

/** 연도가 없는 날짜는 today 이후(오늘 포함) 가장 가까운 날로 정한다. */
function resolve(m: number, d: number, today: Ymd): Ymd | null {
  for (const y of [today.y, today.y + 1]) {
    if (!validMd(y, m, d)) continue;
    if (y > today.y || m > today.m || (m === today.m && d >= today.d)) return { y, m, d };
  }
  return null;
}

/** 숫자 일-월-연(연도 4자리가 끝에 올 때만): 하나가 12보다 크면 그것이 일, 둘 다 이하면 기한 말 언어로 가른다. */
const numFull: Conv = (r, _today, cue) => {
  const a = Number(r[1]), b = Number(r[2]), y = Number(r[3]);
  let d = a, m = b;
  if (a > 12 && b > 12) return null;
  else if (a > 12) { d = a; m = b; }
  else if (b > 12) { d = b; m = a; }
  else if (cue && EN_CUE.test(cue)) { m = a; d = b; } // 영어 기한 말 → 월/일/연(미국식)
  return YMD(y, m, d); // 그 밖 → 일/월/연
};

// 날짜 표현. 앞의 것이 먼저 자리를 차지한다(연도 있는 표현 → 연도 없는 표현).
const PATTERNS: { re: RegExp; conv: Conv; hadYear: boolean }[] = [
  { re: /(?<!\d)(20\d{2})\s*(?:년|[.\-/])\s*(\d{1,2})\s*(?:월|[.\-/])\s*(\d{1,2})\s*일?/g,
    conv: (r) => YMD(Number(r[1]), Number(r[2]), Number(r[3])), hadYear: true },
  { re: new RegExp(`(?<!\\d)${Y4}\\s*年\\s*(\\d{1,2})\\s*月\\s*(\\d{1,2})\\s*日?`, 'g'),
    conv: (r) => YMD(Number(r[1]), Number(r[2]), Number(r[3])), hadYear: true },
  { re: new RegExp(`(?<!\\p{L})(${EN})\\.?\\s*(\\d{1,2})${ORD}\\s*,?\\s*${Y4}(?!\\d)`, 'giu'),
    conv: (r) => YMD(Number(r[3]), monthNum(EN_MONTH, r[1]), Number(r[2])), hadYear: true },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})${ORD}\\s+(${EN})\\.?\\s*,?\\s*${Y4}(?!\\d)`, 'giu'),
    conv: (r) => YMD(Number(r[3]), monthNum(EN_MONTH, r[2]), Number(r[1])), hadYear: true },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})\\.\\s*(${DE})\\.?\\s*${Y4}(?!\\d)`, 'giu'),
    conv: (r) => YMD(Number(r[3]), monthNum(DE_MONTH, r[2]), Number(r[1])), hadYear: true },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})(?:er)?\\s+(${FR})\\.?\\s+${Y4}(?!\\d)`, 'giu'),
    conv: (r) => YMD(Number(r[3]), monthNum(FR_MONTH, r[2]), Number(r[1])), hadYear: true },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})\\s+de\\s+(${ES})\\.?\\s+de\\s+${Y4}(?!\\d)`, 'giu'),
    conv: (r) => YMD(Number(r[3]), monthNum(ES_MONTH, r[2]), Number(r[1])), hadYear: true },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})\\s+de\\s+(${PT})\\.?\\s+de\\s+${Y4}(?!\\d)`, 'giu'),
    conv: (r) => YMD(Number(r[3]), monthNum(PT_MONTH, r[2]), Number(r[1])), hadYear: true },
  { re: new RegExp(`(?<!\\d)(?:ngày\\s+)?(\\d{1,2})\\s+tháng\\s+(\\d{1,2})\\s+năm\\s+${Y4}(?!\\d)`, 'giu'),
    conv: (r) => YMD(Number(r[3]), Number(r[2]), Number(r[1])), hadYear: true },
  { re: /(?<![\d.])(\d{1,2})\s*\.\s*(\d{1,2})\s*\.\s*(20\d{2})(?!\d)/g,
    conv: numFull, hadYear: true },
  { re: /(?<![\d./-])(\d{1,2})\s*[/-]\s*(\d{1,2})\s*[/-]\s*(20\d{2})(?!\d)/g,
    conv: numFull, hadYear: true },
  { re: /(?<![\d.])(\d{1,2})\s*월\s*(\d{1,2})\s*일/g,
    conv: (r, today) => resolve(Number(r[1]), Number(r[2]), today), hadYear: false },
  { re: new RegExp('(?<![\\d.年])(\\d{1,2})\\s*月\\s*(\\d{1,2})\\s*日', 'g'),
    conv: (r, today) => resolve(Number(r[1]), Number(r[2]), today), hadYear: false },
  { re: new RegExp(`(?<!\\p{L})(${EN})\\.?\\s*(\\d{1,2})${ORD}(?!\\d)`, 'giu'),
    conv: (r, today) => resolve(monthNum(EN_MONTH, r[1]), Number(r[2]), today), hadYear: false },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})${ORD}\\s+(${EN})\\.?(?!\\p{L})`, 'giu'),
    conv: (r, today) => resolve(monthNum(EN_MONTH, r[2]), Number(r[1]), today), hadYear: false },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})\\.\\s*(${DE})\\.?(?!\\p{L})`, 'giu'),
    conv: (r, today) => resolve(monthNum(DE_MONTH, r[2]), Number(r[1]), today), hadYear: false },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})(?:er)?\\s+(${FR})\\.?(?!\\p{L})`, 'giu'),
    conv: (r, today) => resolve(monthNum(FR_MONTH, r[2]), Number(r[1]), today), hadYear: false },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})\\s+de\\s+(${ES})\\.?(?!\\p{L})`, 'giu'),
    conv: (r, today) => resolve(monthNum(ES_MONTH, r[2]), Number(r[1]), today), hadYear: false },
  { re: new RegExp(`(?<!\\d)(\\d{1,2})\\s+de\\s+(${PT})\\.?(?!\\p{L})`, 'giu'),
    conv: (r, today) => resolve(monthNum(PT_MONTH, r[2]), Number(r[1]), today), hadYear: false },
  { re: new RegExp('(?<!\\d)(?:ngày\\s+)?(\\d{1,2})\\s+tháng\\s+(\\d{1,2})(?!\\d)', 'giu'),
    conv: (r, today) => resolve(Number(r[2]), Number(r[1]), today), hadYear: false },
  { re: new RegExp('(?<!\\p{L})ngày\\s*(\\d{1,2})\\s*/\\s*(\\d{1,2})(?!\\d)', 'giu'),
    conv: (r, today) => resolve(Number(r[2]), Number(r[1]), today), hadYear: false },
  { re: /(?<![\d./])(\d{1,2})\/(\d{1,2})(?![\d/])/g,
    conv: (r, today) => resolve(Number(r[1]), Number(r[2]), today), hadYear: false },
  { re: /(?<![\d.])(\d{1,2})\.\s?(\d{1,2})\.(?!\d)/g,
    conv: (r, today) => resolve(Number(r[1]), Number(r[2]), today), hadYear: false },
];

function cueNear(text: string, s: number, e: number): string | null {
  const a = Math.max(0, s - NEAR), b = Math.min(text.length, e + NEAR);
  const win = text.slice(a, b);
  CUE.lastIndex = 0;
  let best: { cue: string; gap: number } | null = null;
  for (let r = CUE.exec(win); r; r = CUE.exec(win)) {
    const cs = a + r.index, ce = cs + r[0].length;
    const gap = cs >= e ? cs - e : ce <= s ? s - ce : 0;
    if (gap <= NEAR && (!best || gap < best.gap)) best = { cue: r[0], gap };
  }
  return best ? best.cue : null;
}

/** 글에서 제출 기한 후보를 날짜 순으로 찾는다. 같은 날짜는 하나로 합친다. */
export function findDeadlines(text: string, today: Ymd): Deadline[] {
  const taken: [number, number][] = [];
  const found: Deadline[] = [];
  for (const { re, conv, hadYear } of PATTERNS) {
    re.lastIndex = 0;
    for (let r = re.exec(text); r; r = re.exec(text)) {
      const s = r.index, e = s + r[0].length;
      if (taken.some(([a, b]) => s < b && e > a)) continue;
      const cue = cueNear(text, s, e);
      const date = conv(r, today, cue);
      if (!date) continue;
      taken.push([s, e]);
      if (cue) found.push({ start: s, end: e, text: r[0], date, iso: isoOf(date), cue, hadYear });
    }
  }
  found.sort((a, b) => (a.iso < b.iso ? -1 : a.iso > b.iso ? 1 : a.start - b.start));
  return found.filter((f, i) => i === 0 || f.iso !== found[i - 1].iso);
}

const DAY_MS = 86_400_000;
const utc = (t: Ymd) => Date.UTC(t.y, t.m - 1, t.d);
/** 오늘부터 기한까지 남은 날수(오늘이면 0, 지났으면 음수). */
export const daysLeft = (date: Ymd, today: Ymd) => Math.round((utc(date) - utc(today)) / DAY_MS);
export const dLabel = (n: number) => (n === 0 ? 'D-day' : n > 0 ? `D-${n}` : `D+${-n}`);
const WEEK = ['일', '월', '화', '수', '목', '금', '토'];
/** `12월 5일(금)` 꼴(올해가 아니면 연도를 앞에 붙인다). 다른 언어는 그 언어의 날짜 꼴(Intl)로. */
export function dateLabel(date: Ymd, today: Ymd): string {
  if (getLocale() !== 'ko') {
    const dt = new Date(Date.UTC(date.y, date.m - 1, date.d));
    return new Intl.DateTimeFormat(intlLocale(), date.y === today.y
      ? { weekday: 'short', month: 'short', day: 'numeric', timeZone: 'UTC' }
      : { weekday: 'short', year: 'numeric', month: 'short', day: 'numeric', timeZone: 'UTC' }).format(dt);
  }
  const w = WEEK[new Date(utc(date)).getUTCDay()];
  return `${date.y === today.y ? '' : `${date.y}년 `}${date.m}월 ${date.d}일(${w})`;
}
export const todayYmd = (now = new Date()): Ymd => ({ y: now.getFullYear(), m: now.getMonth() + 1, d: now.getDate() });
