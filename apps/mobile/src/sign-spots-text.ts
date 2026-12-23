// "(인)·(서명)" 자리 글자 규칙. DOM·엔진과 무관한 순수 함수라 node 시험이 바로 읽는다.
// 쪽 좌표(배율 1, px/pt) 사각형과 놓을 점. lead면 "서명:" 같은 라벨이라 (cx, cy)는 놓을 것의 왼쪽 끝이다(글자 뒤 빈 곳).
export type Spot = { page: number; x: number; y: number; w: number; h: number; cx: number; cy: number; lead?: true };

// ── 표지 단어 표(한 곳에서 관리: 글자 찾기·HWP 질의가 함께 쓴다) ─────────────────
// 화면 언어와 상관없이 모든 언어의 표지를 함께 찾는다(서류 언어 기준).
// 괄호 표지: 괄호 '('·'（' 안(앞뒤 공백 허용). 라틴 글자는 대소문자 무시(i 플래그).
export const BRACKET_WORDS: string[] = [
  // 한국어(기존)
  '서명 또는 인', '서명 또는 날인', '서명 또는 서명', '서명/인', '서명', '날인', '인', '印',
  // 영어·독일어·스페인/이탈리아어·프랑스어·포르투갈어
  'signature', 'sign', 'signed', 'Unterschrift', 'firma', 'assinatura',
  // 일본어·중국어
  '署名', '捺印', '押印', 'サイン',
  '签名', '簽名', '签字', '簽字', '盖章', '蓋章', '签章', '簽章', '签名盖章', '簽名蓋章',
  // 베트남어(괄호 안 짧은 지시문은 VI_DIRECTIVE가 받는다)
  'Ký tên', 'chữ ký',
];

// 라벨 표지: 뒤에 공백 0개 이상 + ':'·'：'가 꼭 있어야 한다.
export const LABEL_WORDS: string[] = [
  '서명',
  'Signature', 'Signed', 'Unterschrift', 'Firma', 'Assinatura',
  '署名', 'サイン', '签名', '簽名', '签字', '簽字',
  'Chữ ký', 'Ký tên',
];

// 정규식 꼴 라벨("Signature of …:"처럼 뒤따르는 글자 수 제한). HWP 질의에서는 뺀다.
export const LABEL_PATTERNS: string[] = [
  'Signature of [^:：\\n]{1,30}',
  'Firma del [^:：\\n]{1,30}',
  'Firma de la [^:：\\n]{1,30}',
  'Assinatura do [^:：\\n]{1,30}',
  'Assinatura da [^:：\\n]{1,30}',
];

// 일본 양식 단독 표지(괄호 없이도 자리).
const STANDALONE = '㊞';

// 베트남어 괄호 안 짧은 지시문: "(Ký"로 시작하고 괄호 안이 40자 이하.
// (Ký, ghi rõ họ tên)·(Ký và ghi rõ họ tên)·(Ký tên, đóng dấu) 등.
const VI_DIRECTIVE = 'Ký[^)）\\n]{0,38}';

// HWP 엔진 찾기용 베트남어 고정 문자열(엔진은 정규식을 못 쓰므로 지시문 대표꼴을 그대로 넣는다).
export const VI_FIXED_BRACKETS: string[] = [
  '(Ký, ghi rõ họ tên)',
  '(Ký và ghi rõ họ tên)',
  '(Ký tên, đóng dấu)',
  '(Ký, đóng dấu)',
];

const esc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
// 단어 안 띄어쓰기는 폭넓게, '/'는 반각·전각 모두 받는다(기존 한국어 규칙 유지).
const wordRe = (w: string) => esc(w).replace(/ /g, '\\s*').replace(/\//g, '\\s*[/／]\\s*');
const byLenDesc = (a: string, b: string) => [...b].length - [...a].length || (a < b ? -1 : 1);

const bracketAlt = BRACKET_WORDS.map(wordRe).sort(byLenDesc).join('|');
const BRACKET = new RegExp(`[(（]\\s*(?:${bracketAlt})\\s*[)）]|[(（]\\s*${VI_DIRECTIVE}[)）]|${STANDALONE}`, 'giu');

const isLatinHead = (w: string) => /^[A-Za-z]/.test(w);
const latinAlt = [...LABEL_WORDS.filter(isLatinHead).map(wordRe), ...LABEL_PATTERNS].sort(byLenDesc).join('|');
const cjkAlt = LABEL_WORDS.filter((w) => !isLatinHead(w)).map(wordRe).sort(byLenDesc).join('|');
// 라틴 단어 앞에만 글자가 오면 안 된다("Design:"의 "sign:" 제외). 한자·한글 표지는 글자 사이에도 붙는다.
const LABEL = new RegExp(`(?:(?<!\\p{L})(?:${latinAlt})|(?:${cjkAlt}))\\s*[:：]`, 'giu');

/** 글에서 자리 표지의 [시작, 끝) 글자 범위. 겹치면 앞의 것(긴 것 우선)만 남긴다. */
export function findSpotRanges(text: string): { start: number; end: number; label: boolean }[] {
  const all: { start: number; end: number; label: boolean }[] = [];
  for (const m of text.matchAll(BRACKET)) all.push({ start: m.index!, end: m.index! + m[0].length, label: false });
  for (const m of text.matchAll(LABEL)) all.push({ start: m.index!, end: m.index! + m[0].length, label: true });
  all.sort((a, b) => a.start - b.start || b.end - a.end);
  const out: typeof all = [];
  for (const r of all) if (!out.length || r.start >= out[out.length - 1].end) out.push(r);
  return out;
}

/** HWP 엔진 문자열 찾기용 질의 묶음. 묶음마다 표지 단어(word)와 그 단어의 [질의, 라벨 여부] 목록.
 * findHwpSpots는 단어가 문서에 있을 때만 그 묶음의 질의를 돌린다(질의 수가 많아 큰 문서에서 느려지지 않게). */
export function hwpSignQueryGroups(): { word: string; queries: [string, boolean][] }[] {
  const groups = new Map<string, [string, boolean][]>();
  const seen = new Set<string>();
  const push = (word: string, q: string, label: boolean) => {
    const k = `${label ? 1 : 0}:${q}`;
    if (seen.has(k)) return;
    seen.add(k);
    let g = groups.get(word);
    if (!g) groups.set(word, (g = []));
    g.push([q, label]);
  };
  // 라틴 단어는 대문자 시작·소문자 두 꼴(엔진 찾기의 대소문자 처리에 기대지 않는다). 한글·한자는 그대로 한 꼴.
  const variants = (w: string): string[] => {
    const lo = w.charAt(0).toLowerCase() + w.slice(1);
    const hi = w.charAt(0).toUpperCase() + w.slice(1);
    return [...new Set([hi, lo])];
  };
  // 묶음 단어는 띄어쓰기·'/' 앞 첫 토막(예: '서명 또는 인' → '서명')이라 문서에 있는지 한 번에 본다.
  const head = (w: string) => w.split(/[ /]/)[0].toLowerCase();
  for (const w of BRACKET_WORDS) for (const v of variants(w)) { push(head(w), `(${v})`, false); push(head(w), `（${v}）`, false); }
  for (const w of LABEL_WORDS) for (const v of variants(w)) { push(head(w), `${v}:`, true); push(head(w), `${v} :`, true); push(head(w), `${v}：`, true); }
  for (const q of VI_FIXED_BRACKETS) push('ký', q, false);
  return [...groups].map(([word, queries]) => ({ word, queries }));
}

/** HWP 엔진 문자열 찾기용 질의 목록 [질의, 라벨 여부]. 위 표에서 만든다. */
export function hwpSignQueries(): [string, boolean][] {
  return hwpSignQueryGroups().flatMap((g) => g.queries);
}

/** 놓을 점. 괄호 표지는 그 글자 가운데, 라벨은 글자 오른쪽 뒤(글자 높이의 반만큼 띄운 곳)를 왼쪽 끝으로(lead). */
export function spotCenter(r: { x: number; y: number; w: number; h: number }, label: boolean): { cx: number; cy: number; lead?: true } {
  return label ? { cx: r.x + r.w + r.h * 0.5, cy: r.y + r.h / 2, lead: true } : { cx: r.x + r.w / 2, cy: r.y + r.h / 2 };
}

/** 폭 w(쪽 좌표)인 서명·도장을 놓을 가운데 x. 라벨 자리는 왼쪽 끝이 cx에 오도록 반 폭만큼 오른쪽으로. */
export const placeX = (s: Pick<Spot, 'cx' | 'lead'>, w: number) => (s.lead ? s.cx + w / 2 : s.cx);

/** 도장이면 글자 높이의 2.2배(mm). 서명은 기본 크기를 쓰므로 undefined. */
export const stampMmFor = (h: number) => Math.round(((h * 2.2 * 25.4) / 96) * 10) / 10;

/** PDF 글자 조각(쪽 px, y는 바닥선)에서 자리를 얻는다. 조각 안의 글자 위치는 폭을 글자 수로 나눠 가늠한다. */
export function spotsInPieces(page: number, pieces: { str: string; left: number; right: number; y: number; h: number }[]): Spot[] {
  const out: Spot[] = [];
  for (const p of pieces) {
    const n = [...p.str].length || 1;
    const cw = (p.right - p.left) / n;
    for (const r of findSpotRanges(p.str)) {
      const a = [...p.str.slice(0, r.start)].length, b = [...p.str.slice(0, r.end)].length;
      const rect = { x: p.left + cw * a, y: p.y - p.h, w: cw * (b - a), h: p.h };
      out.push({ page, ...rect, ...spotCenter(rect, r.label) });
    }
  }
  return out;
}

/** 쪽 번호 → 위에서 아래 순으로 정렬. */
export const order = (s: Spot[]) => s.sort((a, b) => a.page - b.page || a.y - b.y || a.x - b.x);
