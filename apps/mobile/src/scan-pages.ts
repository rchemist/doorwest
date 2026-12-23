// 쪽 정리의 순수 모델: 촬영한 쪽의 순서를 옮기고·빼고·되돌리고, "휜 종이 펴기" 스위치 값을 기억한다.
// 파일이나 화면은 만지지 않는다 — 화면(scan-review.ts)이 이 모델을 바꿔 가며 그리고, 연결(scan.ts)이 최종 순서를 받아 PDF를 만든다.
// 이 파일은 node 시험(fixtures/scan-pages.test.mjs)이 그대로 불러 쓴다(다듬을 때마다 새 상태를 돌려준다).

/** 한 쪽: scan-tmp 안 JPEG 경로와 촬영 순서 번호(1부터). 번호는 옮겨도 그 쪽에 붙어 다닌다. */
export type ScanPage = { path: string; n: number };

/** 쪽 정리 상태. order가 지금 순서, removed는 빼기 되돌리기 더미(끝이 마지막으로 뺀 쪽). */
export type ScanPages = {
  order: ScanPage[];
  removed: { page: ScanPage; at: number }[];
  dewarp: boolean; // "휜 종이 펴기" 스위치(스캔 전체에 한 번, 마지막 선택을 화면이 저장소에 기억한다)
};

/** 촬영 순서대로 쪽 정리를 시작한다. */
export function initPages(paths: readonly string[], dewarp = false): ScanPages {
  return { order: paths.map((path, i) => ({ path, n: i + 1 })), removed: [], dewarp };
}

/** 지금 남은 쪽 수. */
export function pageCount(s: ScanPages): number {
  return s.order.length;
}

/** i번째 쪽을 dir(-1 앞으로·+1 뒤로)로 한 칸 옮긴다. 못 옮기는 자리(맨 앞·맨 뒤)면 null. */
export function movePage(s: ScanPages, i: number, dir: -1 | 1): ScanPages | null {
  const j = i + dir;
  if (i < 0 || i >= s.order.length || j < 0 || j >= s.order.length) return null;
  const order = s.order.slice();
  [order[i], order[j]] = [order[j], order[i]];
  return { ...s, order };
}

/** i번째 쪽을 뺀다. 되돌리기를 위해 뺀 자리를 기억한다. */
export function removePage(s: ScanPages, i: number): ScanPages | null {
  if (i < 0 || i >= s.order.length) return null;
  const order = s.order.slice();
  const [page] = order.splice(i, 1);
  return { ...s, order, removed: [...s.removed, { page, at: i }] };
}

/** 되돌릴 빼기가 있는지. */
export function canUndo(s: ScanPages): boolean {
  return s.removed.length > 0;
}

/** 마지막으로 뺀 기록: 뺀 쪽과 뺐을 때의 자리(0부터). 알림 문구 "N쪽을 뺐어요"의 N은 at+1(지금 화면 번호 체계). 없으면 null. */
export function lastRemoved(s: ScanPages): { page: ScanPage; at: number } | null {
  return s.removed.length ? s.removed[s.removed.length - 1] : null;
}

/** 마지막 빼기를 원래 자리로 되돌린다. 되돌릴 게 없으면 null. */
export function undoRemove(s: ScanPages): ScanPages | null {
  if (!s.removed.length) return null;
  const { page, at } = s.removed[s.removed.length - 1];
  const order = s.order.slice();
  order.splice(Math.min(at, order.length), 0, page);
  return { ...s, order, removed: s.removed.slice(0, -1) };
}

/** "휜 종이 펴기" 스위치를 바꾼다. */
export function setDewarp(s: ScanPages, on: boolean): ScanPages {
  return s.dewarp === on ? s : { ...s, dewarp: on };
}

/** 펴기 계산 캐시의 키: 방식은 정밀 하나뿐이므로 경로 그대로가 키다. */
export function dewarpCacheKey(path: string): string {
  return path;
}

/** 펴기에 넣을 그림과 가장자리 안내. `path`는 쪽 정리 화면의 기본 쪽(자른 쪽),
 * `photoByBase`는 자체 촬영 쪽의 (기본 경로 → 원본 사진 경로)짝(OS 스캐너 쪽은 없다).
 * - 정밀 + 모서리를 자동으로 잡은 쪽: **원본 사진**, `framed=false`. 자동으로 자른 쪽에는 배경이 남아 있어 그걸
 *   테두리까지 넓혀 펴면 배경이 쪽 안으로 끌려 들어간다.
 * - 모서리를 고친 쪽(쪽에 맞게 자른 쪽), 원본이 없는 쪽(OS 스캐너), 기본 방식: 자른 쪽, `framed` 기본값(`undefined`). */
export function dewarpInput(
  mode: 'basic' | 'precise',
  cornersFixed: boolean,
  path: string,
  photoByBase: ReadonlyMap<string, string>,
): { path: string; framed: false | undefined } {
  const photo = mode === 'precise' && !cornersFixed ? photoByBase.get(path) : undefined;
  return photo !== undefined ? { path: photo, framed: false } : { path, framed: undefined };
}

/** 쪽 판정: 편 쪽의 글줄에서 읽힌 글자 수가 원본의 85% 미만이면 펴는 동안 글자를 잃은 것이므로 원본 쪽을 쓴다.
 * true = 편 쪽을 쓴다, false = 원본 쪽과 원본 글줄을 쓴다. 글자 수만 보는 단순하고 정해진 규칙(같은 입력이면 같은 답).
 * 0.85를 17/20으로 곱셈으로 비교해 소수 오차가 없게 한다. 원본이 빈 쪽(글자 없음)이면 편 쪽이 못하다 볼 이유가 없다(0 ≥ 0). */
export function keepFlat(flat: readonly { text: string }[], orig: readonly { text: string }[]): boolean {
  const chars = (lines: readonly { text: string }[]) => lines.reduce((n, l) => n + l.text.length, 0);
  return chars(flat) * 20 >= chars(orig) * 17;
}
