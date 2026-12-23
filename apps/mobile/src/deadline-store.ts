// 기한 기억: 문서별로 "가장 가까운 미래 기한(ISO)"과 "띠를 닫았는지"를 이 기기 localStorage에만 둔다.
// 홈 목록의 D-n과 문서 화면의 띠가 함께 쓴다. 저장소가 막힌 환경에서도 앱은 산다.
import { daysLeft, dLabel, todayYmd, type Ymd } from './deadline-find.ts';

const NEXT_KEY = 'dw.deadline.next.v1'; // { [문서 id]: "YYYY-MM-DD" }
const HIDE_KEY = 'dw.deadline.hide.v1'; // { [문서 id]: 1 }

function load(key: string): Record<string, string | number> {
  try {
    const v = JSON.parse(localStorage.getItem(key) ?? '{}');
    return v && typeof v === 'object' && !Array.isArray(v) ? v : {};
  } catch { return {}; }
}
function save(key: string, v: Record<string, string | number>) {
  try { localStorage.setItem(key, JSON.stringify(v)); } catch { /* 못 기억해도 앱은 산다 */ }
}

export function parseIso(iso: string): Ymd | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  return m ? { y: Number(m[1]), m: Number(m[2]), d: Number(m[3]) } : null;
}

/** 문서의 가장 가까운 미래 기한을 기억한다. null이면 지운다. */
export function rememberDeadline(id: string, iso: string | null) {
  const all = load(NEXT_KEY);
  if (iso) all[id] = iso; else delete all[id];
  save(NEXT_KEY, all);
}

/** 홈 목록 부제에 붙일 "D-3". 기억한 기한이 없거나 이미 지났으면 null(지난 날짜는 보이지 않는다). */
export function homeDeadlineLabel(id: string, today: Ymd = todayYmd()): string | null {
  const iso = load(NEXT_KEY)[id];
  const date = typeof iso === 'string' ? parseIso(iso) : null;
  if (!date) return null;
  const n = daysLeft(date, today);
  return n >= 0 ? dLabel(n) : null;
}

/** 지워진 문서의 기억을 치운다. */
export function pruneDeadlines(liveIds: string[]) {
  const live = new Set(liveIds);
  for (const key of [NEXT_KEY, HIDE_KEY]) {
    const all = load(key);
    const stale = Object.keys(all).filter((id) => !live.has(id));
    if (!stale.length) continue;
    for (const id of stale) delete all[id];
    save(key, all);
  }
}

export const bandHidden = (id: string): boolean => load(HIDE_KEY)[id] === 1;
export function hideBand(id: string) {
  const all = load(HIDE_KEY);
  all[id] = 1;
  save(HIDE_KEY, all);
}
