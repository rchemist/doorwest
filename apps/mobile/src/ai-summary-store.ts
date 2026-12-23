// AI 요약 저장: 문서별 최근 요약을 이 기기 localStorage에만 둔다. 서버로 보내지 않는다.
// 키는 최근 문서와 같은 문서 id(currentDoc.id)다. 문서가 지워지면 그 요약도 치운다.
// 저장소가 막힌 환경에서도 앱은 산다(deadline-store.ts와 같은 방식).
export type SummaryRec = {
  /** ai-ask 결과 카드에 보인 그대로의 글 */
  text: string;
  /** aiConfig의 provider id(보여 줄 때는 aiProviderName으로 바꾼다) */
  provider: string;
  /** aiConfig의 model id */
  model: string;
  /** 저장 시각(ms) */
  savedAt: number;
};

const KEY = 'dw.ai-summary.v1';
/** 한 기기에 기억하는 문서 수 상한 */
export const SUMMARY_CAP = 100;

type All = Record<string, SummaryRec>;

/** 상한을 넘는 가장 오래된 문서부터 버린다(순수 함수, 시험용). */
export function capSummaries(all: All, cap = SUMMARY_CAP): All {
  const ids = Object.keys(all);
  if (ids.length <= cap) return all;
  const byAge = ids.sort((a, b) => all[a].savedAt - all[b].savedAt);
  const out: All = { ...all };
  for (const id of byAge.slice(0, ids.length - cap)) delete out[id];
  return out;
}

/** 살아 있는 문서 id만 남긴다(순수 함수, 시험용). */
export function keepSummaries(all: All, liveIds: string[]): All {
  const live = new Set(liveIds);
  const out: All = {};
  for (const [id, rec] of Object.entries(all)) if (live.has(id)) out[id] = rec;
  return out;
}

function load(): All {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '{}');
    if (!v || typeof v !== 'object' || Array.isArray(v)) return {};
    const out: All = {};
    for (const [id, r] of Object.entries(v as Record<string, unknown>)) {
      const rec = r as Partial<SummaryRec>;
      if (typeof id === 'string' && typeof rec?.text === 'string' && typeof rec?.savedAt === 'number') {
        out[id] = { text: rec.text, provider: typeof rec.provider === 'string' ? rec.provider : '', model: typeof rec.model === 'string' ? rec.model : '', savedAt: rec.savedAt };
      }
    }
    return out;
  } catch { return {}; }
}

function save(all: All) {
  try { localStorage.setItem(KEY, JSON.stringify(all)); } catch { /* 못 기억해도 앱은 산다 */ }
}

/** 이 문서의 저장된 요약. 없거나 깨졌으면 null. */
export function getSummary(id: string): SummaryRec | null {
  return load()[id] ?? null;
}

/** 요약을 기억한다. 상한을 넘으면 가장 오래된 문서부터 버린다. */
export function saveSummary(id: string, rec: SummaryRec): void {
  save(capSummaries({ ...load(), [id]: rec }));
}

/** 문서가 지워지면 그 요약도 치운다. */
export function clearSummary(id: string): void {
  const all = load();
  if (!(id in all)) return;
  delete all[id];
  save(all);
}
