// crates/dw-compare의 결과(Report)를 화면 말로 옮긴다. DOM을 쓰지 않아 시험할 수 있다.
import { t, tx } from './i18n.ts';

export interface Place {
  area: string;
  section?: number;
  page?: number;
  paragraph?: number;
  table?: number;
  row?: number;
  column?: number;
  slide?: number;
  sheet?: string;
  cell?: string;
}

export interface Side {
  text: string;
  /** 다른 낱말들(UTF-16 단위, 앞에서부터). */
  spans: [number, number][];
}

export interface Change {
  kind: 'added' | 'removed' | 'changed' | 'moved';
  place: Place;
  old?: Side;
  new?: Side;
}

export interface Report {
  identical: boolean;
  formattingOnly: boolean;
  truncated: boolean;
  counts: { added: number; removed: number; changed: number; moved: number };
  changes: Change[];
}

const AREAS: Record<string, () => string> = {
  body: () => t('본문'),
  header: () => t('머리말'),
  footer: () => t('꼬리말'),
  footnote: () => t('각주'),
  endnote: () => t('미주'),
  textBox: () => t('글상자'),
  caption: () => t('캡션'),
  comment: () => t('메모'),
  equation: () => t('수식'),
  masterPage: () => t('바탕쪽'),
  notes: () => t('슬라이드 노트'),
  sheetName: () => t('시트 이름'),
};

/** 사람이 알아보는 자리: `3쪽, 표 1, 2행 2열`, `예산 시트 B7`. */
export function placeLabel(place: Place): string {
  const parts: string[] = [];
  if (place.sheet !== undefined) parts.push(place.cell ? tx('{sheet} 시트 {cell}', { sheet: place.sheet, cell: place.cell }) : tx('{sheet} 시트', { sheet: place.sheet }));
  if (place.slide !== undefined) parts.push(tx('슬라이드 {n}', { n: place.slide }));
  if (place.page !== undefined) parts.push(tx('{n}쪽', { n: place.page }));
  if (place.table !== undefined && place.row !== undefined && place.column !== undefined) {
    parts.push(tx('표 {t}, {r}행 {c}열', { t: place.table, r: place.row, c: place.column }));
  }
  const area = place.area === 'slide' || place.area === 'sheet' ? undefined : AREAS[place.area];
  if (area && (place.area !== 'body' || parts.length === 0 || place.table === undefined)) parts.push(area());
  if (place.area === 'body' && place.page === undefined && place.table === undefined && place.paragraph !== undefined) {
    parts.push(tx('{n}번째 문단', { n: place.paragraph }));
  }
  return parts.join(', ');
}

export const kindLabel = (kind: Change['kind']): string =>
  ({ added: () => t('새로 넣음'), removed: () => t('지움'), changed: () => t('고침'), moved: () => t('옮김') })[kind]();

/** 글을 같은 부분과 다른 부분으로 차례대로 나눈다. */
export function split({ text, spans }: Side): { text: string; marked: boolean }[] {
  const out: { text: string; marked: boolean }[] = [];
  let done = 0;
  const add = (end: number, marked: boolean): void => {
    if (end > done) out.push({ text: text.slice(done, end), marked });
    done = Math.max(done, end);
  };
  for (const [start, end] of spans) {
    add(start, false);
    add(end, true);
  }
  add(text.length, false);
  return out;
}

/** 찾기에 넣을 글의 가장 긴 길이. */
const MAX_TERM = 80;

/** 그 자리를 문서에서 찾을 말. 바뀐 낱말, 다음은 그 줄에서 바뀐 곳 둘레. */
export function searchTerms({ text, spans }: Side): string[] {
  const [start, end] = spans[0] ?? [0, 0];
  const from = text.lastIndexOf('\n', start - 1) + 1;
  const stop = text.indexOf('\n', start);
  const to = stop < 0 ? text.length : stop;
  const trim = (s: string): string => s.replace(/^…|…$/g, '').trim();
  const word = trim(text.slice(start, Math.min(end, to)));
  const left = to - from <= MAX_TERM ? from : Math.max(from, Math.min(start - 20, to - MAX_TERM));
  const line = trim(text.slice(left, Math.min(to, left + MAX_TERM)));
  return [...new Set([word, line])].filter((s) => s && s.length <= MAX_TERM);
}

/** 편집기의 찾기(`search_text`)가 돌려주는 자리. 구역·문단은 0부터. */
export interface Hit {
  section: number;
  paragraph: number;
  charOffset: number;
  inTable: boolean;
  context: string;
}

/** `search_text`의 답(앞뒤 표시 줄에 싸인 JSON)에서 찾은 자리들. */
export function parseHits(content: string): Hit[] {
  try {
    const data = JSON.parse(content.slice(content.indexOf('\n') + 1, content.lastIndexOf('\n'))) as { hits?: Hit[] };
    return data.hits ?? [];
  } catch {
    return [];
  }
}

/** 찾은 것 가운데 바뀐 그 자리의 순번(1부터). 그 문단에 없으면 null. */
export function pickHit(hits: Hit[], place: Place, side: Side): number | null {
  if (place.area !== 'body' || place.paragraph === undefined) return null;
  const inTable = place.table !== undefined;
  const at = side.spans[0]?.[0] ?? 0;
  const offset = at - (side.text.lastIndexOf('\n', at - 1) + 1);
  let best: number | null = null;
  let score = Infinity;
  let tied = false;
  hits.forEach((hit, i) => {
    if (hit.section !== (place.section ?? 1) - 1 || hit.paragraph !== place.paragraph! - 1 || hit.inTable !== inTable) return;
    // 표는 같은 문단에 칸이 여럿이라, 둘레 글이 그 칸의 글인 것을 앞세운다.
    const far = Math.abs(hit.charOffset - offset) + (side.text.includes(hit.context.trim()) ? 0 : 1e6);
    if (far === score) tied = true;
    else if (far < score) [best, score, tied] = [i + 1, far, false];
  });
  // 같은 글이 든 칸이 여럿이면 어느 칸인지 알 수 없다. 틀린 칸을 가리키지 않는다.
  return inTable && (tied || score >= 1e6) ? null : best;
}
