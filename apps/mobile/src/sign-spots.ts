// "(인)·(서명)" 자리 찾기. 글자 규칙은 순수 함수(node 시험), 문서에서 위치를 얻는 쪽은 HWP·PDF 각자.
import type { HwpDocument } from '@rhwp/core';
import { onScaleChange } from './zoom';
import { t } from './i18n.ts';

export type { Spot } from './sign-spots-text';
import { hwpSignQueryGroups, order, spotCenter, type Spot } from './sign-spots-text';
export { placeX, stampMmFor, spotsInPieces } from './sign-spots-text';

// ── HWP ────────────────────────────────────────────────────
type Rect = { pageIndex: number; x: number; y: number; width: number; height: number };
type Hit = { sec: number; para: number; charOffset: number; length: number; cellContext?: { parentPara: number; ctrlIdx: number; cellIdx: number; cellPara: number } };
// 질의 묶음은 sign-spots-text.ts의 표에서 만든다(모든 언어 표지를 함께 찾는다).
const HWP_GROUPS = hwpSignQueryGroups();

/** 엔진 찾기는 대소문자를 가리지 않으므로(case_sensitive=false) 대소문자만 다른 질의는 한 번만 돌린다. */
const hitsOf = (doc: HwpDocument, q: string): Hit[] => {
  try { const r = JSON.parse(doc.searchAllText(q, false, true)); return Array.isArray(r) ? r : []; } catch { return []; }
};

/** 엔진 찾기로 HWP의 자리를 얻는다. 같은 글자 자리의 중복(괄호 안 서명 + 서명:)은 한 번만. */
export function findHwpSpots(doc: HwpDocument): Spot[] {
  const spots: Spot[] = [];
  const ran = new Set<string>();
  const queries: [string, boolean][] = [];
  for (const g of HWP_GROUPS) {
    if (!hitsOf(doc, g.word).length) continue; // 이 언어 표지 단어가 문서에 없다
    for (const [q, label] of g.queries) {
      const k = q.toLowerCase();
      if (!ran.has(k)) { ran.add(k); queries.push([q, label]); }
    }
  }
  for (const [q, label] of queries) {
    for (const h of hitsOf(doc, q)) {
      let rs: Rect[] = [];
      try {
        rs = h.cellContext
          ? JSON.parse(doc.getSelectionRectsInCell(h.sec, h.cellContext.parentPara, h.cellContext.ctrlIdx, h.cellContext.cellIdx, h.cellContext.cellPara, h.charOffset, h.cellContext.cellPara, h.charOffset + h.length))
          : JSON.parse(doc.getSelectionRects(h.sec, h.para, h.charOffset, h.para, h.charOffset + h.length));
      } catch { continue; }
      if (!Array.isArray(rs) || !rs.length) continue;
      const last = rs[rs.length - 1];
      const r = { x: rs[0].x, y: rs[0].y, w: rs.length === 1 ? last.width : rs[0].width, h: rs[0].height };
      if (spots.some((s) => s.page === rs[0].pageIndex && Math.abs(s.x - r.x) < 2 && Math.abs(s.y - r.y) < 2)) continue;
      spots.push({ page: rs[0].pageIndex, ...r, ...spotCenter(r, label) });
    }
  }
  return order(spots);
}

// ── 맥박 표시 ──────────────────────────────────────────────
// 쪽 위에 놓는 눌러지는 표시. 확대·축소에는 다시 놓고, 놓거나 도구가 바뀌면 거둔다.
let layer: { spots: Spot[]; els: HTMLButtonElement[] } | null = null;
let offScale: (() => void) | null = null;

export function clearSpots(): void {
  if (!layer) return;
  for (const e of layer.els) e.remove();
  layer = null;
  offScale?.(); offScale = null;
}
export const hasSpots = () => layer !== null;

/** 표시를 띄우고 첫 자리로 스크롤한다. 누르면 onPick. 반환: 띄운 개수. */
function nearestSpot(lay: { spots: Spot[]; els: HTMLButtonElement[] }, x: number, y: number): Spot | null {
  let best: Spot | null = null, bestD = Infinity;
  lay.els.forEach((el, i) => {
    const r = el.getBoundingClientRect();
    if (x < r.left || x > r.right || y < r.top || y > r.bottom) return;
    const d = (x - (r.left + r.right) / 2) ** 2 + (y - (r.top + r.bottom) / 2) ** 2;
    if (d < bestD) { bestD = d; best = lay.spots[i]; }
  });
  return best;
}

export function showSpots(spots: Spot[], pageEls: () => HTMLElement[], scale: () => number, onPick: (s: Spot) => void, what = '서명·도장'): number {
  // what은 호출부(main.ts)가 주는 말('사진' 또는 기본값)이라 한국어 그대로 올 수 있다. 검사기가 읽도록 리터럴 키로 나눠 번역한다.
  const whatT = what === "사진" ? t("사진") : what === "도장" ? t("도장") : what === "서명" ? t("서명") : t("서명·도장");
  clearSpots();
  const pages = pageEls();
  const els: HTMLButtonElement[] = [];
  const lay: { spots: Spot[]; els: HTMLButtonElement[] } = { spots: [], els };
  for (const s of spots) {
    const host = pages[s.page];
    if (!host) continue;
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'sign-spot';
    b.setAttribute('aria-label', t("{what} 자리 {n}", { what: whatT, n: els.length + 1 }));
    // 작은 화면에서는 44px로 키운 상자끼리 겹칠 수 있다. 위에 그려진 상자가 아니라 누른 점에서 가운데가 가장 가까운 자리를 고른다.
    b.addEventListener('click', (e) => { e.stopPropagation(); onPick(nearestSpot(lay, e.clientX, e.clientY) ?? s); });
    host.appendChild(b);
    els.push(b);
    lay.spots.push(s);
  }
  if (!els.length) return 0;
  layer = lay;
  const place = () => {
    const k = scale();
    lay.spots.forEach((s, i) => {
      // 글자보다 조금 크게 둘러 누르기 쉽게, 그래도 손가락 크기(44px)보다 작아지지 않게 가운데를 지켜 키운다.
      const pad = 4;
      const w = Math.max((s.w + pad * 2) * k, 44), h = Math.max((s.h + pad * 2) * k, 44);
      const st = els[i].style;
      st.left = `${(s.x + s.w / 2) * k - w / 2}px`; st.top = `${(s.y + s.h / 2) * k - h / 2}px`;
      st.width = `${w}px`; st.height = `${h}px`;
    });
  };
  place();
  offScale = onScaleChange(place);
  els[0].scrollIntoView({ block: 'center', behavior: 'smooth' });
  return els.length;
}
