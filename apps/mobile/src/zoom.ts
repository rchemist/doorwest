// 문서 확대·축소: 두 손가락 벌리기(핀치), 두 번 누르기, 화면 돌림(가로·세로) 맞춤.
// 배율의 단일 출처다. 쪽 크기·쪽 위에 얹는 모든 것(입력 칸·찾기 표시·PDF 칸·서명)은 getScale()을 쓴다.
// 배율 = 폭 맞춤 배율(fit) × 확대 배수(zoom, 1~4).
//
// 손가락이 움직이는 동안에는 쪽 상자들에 CSS transform만 걸어 부드럽게 미리 보여 주고(아래 '미리 보기' 참고),
// 손을 떼면 새 배율로 쪽 상자 크기를 바꾸고(옛 그림은 CSS로 늘어나 보인다) 손가락 아래 자리가
// 그대로 있도록 스크롤을 맞춘 다음, 화면 가까운 쪽만 새 해상도로 다시 그린다.
//
// 두 번 누르기는 읽기 모드에서만 쓴다. 고치기 모드의 한 번 누르기(칸 열기·서명 놓기·PDF 칸)는
// 첫 누름에 바로 반응해야 하므로, 두 번 누르기를 기다리느라 늦추지 않는다. 고치기에서는 핀치로 확대한다.

// 쪽 목록을 가진 쪽(HWP는 main.ts, PDF는 pdf.ts)이 등록하는 연결점.
export type ZoomSurface = {
  count(): number;
  el(i: number): HTMLElement;
  /** 배율 1의 쪽 크기(문서 단위). */
  size(i: number): [number, number];
  drawn(i: number): boolean;
  /** 지금 배율로 다시 그린다(이미 그려져 있어도). */
  redraw(i: number): void;
  drop(i: number): void;
};

type Anchor = { i: number; fx: number; fy: number };

const MIN = 1;
const MAX = 4;
const DOUBLE = 2.5;
const MAX_PX = 16_000_000; // 캔버스 한 장의 최대 픽셀 수(iOS 한도 4096² 아래)
const DESKTOP_CAP = 900; // 태블릿·넓은 화면에서 쪽 폭 상한
const GUTTER = 32; // 폭 맞춤일 때 좌우 여백 합

const pagesEl = document.getElementById('pages') as HTMLElement;

let surface: ZoomSurface | null = null;
let baseW = 0; // 첫 쪽의 폭(문서 단위). 폭 맞춤 배율을 다시 셀 때 쓴다.
let fit = 1;
let zoom = 1;
let fixedFit = false; // 폭 맞춤 없이 배율 1에서 시작하는 쪽(XLSX 표)
let zoomToken = 0; // 문서가 바뀌면 올라간다(두 번 누르기 확대의 지연 적용이 새 문서에 걸리지 않게)
let fittedWidth = 0; // 폭 맞춤을 계산한 #pages 폭. 폭이 바뀔 때만 다시 맞춘다(키보드는 높이만 바꾼다).
const listeners = new Set<() => void>();

/** 지금 화면 배율(CSS px / 문서 단위). */
export const getScale = () => fit * zoom;
export const getZoom = () => zoom;

/** 배율이 바뀐 뒤(쪽 크기는 이미 바뀐 상태) 쪽 위 덮개를 다시 놓게 한다. 해제 함수를 돌려준다. */
export function onScaleChange(fn: () => void) {
  listeners.add(fn);
  return () => { listeners.delete(fn); };
}

/** 쪽을 새로 배치할 때 부른다. 첫 쪽 폭으로 폭 맞춤 배율을 정한다(확대 배수는 그대로). */
/** fixed가 참이면 폭 맞춤 배율을 1로 둔다(표처럼 원래 크기로 보는 쪽). */
export function setSurface(s: ZoomSurface, firstPageWidth: number, fixed = false) {
  surface = s;
  zoomToken++;
  baseW = firstPageWidth;
  fixedFit = fixed;
  computeFit();
}

/** 새 문서를 열 때: 폭 맞춤으로 돌아간다. */
export function resetZoom() {
  zoom = 1;
  zoomToken++;
  clearPreview();
}

/** 캔버스 백업 배율: 기기 픽셀 비율을 반영하되 한 장이 MAX_PX를 넘지 않게(넘으면 낮은 해상도를 CSS로 늘린다). */
export function backingScale(w: number, h: number) {
  const want = getScale() * devicePixelRatio;
  return Math.min(want, Math.sqrt(MAX_PX / Math.max(1, w * h)));
}

function computeFit() {
  const width = pagesEl.clientWidth;
  if (!width || !baseW) return;
  fittedWidth = width;
  if (fixedFit) { fit = 1; return; }
  // 가로 화면의 노치·다이내믹 아일랜드 자리(좌우 안전 영역 여백)는 빼고 맞춘다.
  const cs = getComputedStyle(pagesEl);
  const inner = width - (parseFloat(cs.paddingLeft) || 0) - (parseFloat(cs.paddingRight) || 0);
  fit = (Math.min(inner, DESKTOP_CAP) - GUTTER) / baseW;
}

// ── 자리 잡기 ────────────────────────────────────────────────
// 화면의 한 점이 어느 쪽의 어디(비율)에 있는지. 쪽 사이 틈이면 가까운 쪽 기준으로 비율이 0~1 밖이 된다.
function anchorAt(cx: number, cy: number): Anchor | null {
  if (!surface) return null;
  const n = surface.count();
  let best: Anchor | null = null;
  let bestD = Infinity;
  for (let i = 0; i < n; i++) {
    const r = surface.el(i).getBoundingClientRect();
    if (!r.width || !r.height) continue;
    const d = cy < r.top ? r.top - cy : cy > r.bottom ? cy - r.bottom : 0;
    if (d < bestD) { bestD = d; best = { i, fx: (cx - r.left) / r.width, fy: (cy - r.top) / r.height }; }
    if (d === 0 || r.top > cy) break; // 쪽은 위에서 아래로 놓여 있다
  }
  return best;
}

function restoreAnchor(a: Anchor | null, cx: number, cy: number) {
  if (!a || !surface || a.i >= surface.count()) return;
  const r = surface.el(a.i).getBoundingClientRect();
  pagesEl.scrollLeft += r.left + a.fx * r.width - cx;
  pagesEl.scrollTop += r.top + a.fy * r.height - cy;
}

// ── 적용 ────────────────────────────────────────────────────
let redrawTimer = 0;

// 쪽 상자 크기를 지금 배율로 바꾸고 덮개를 다시 놓는다. 그림은 아직 옛 해상도(CSS로 늘어남).
function applyBoxes() {
  if (!surface) return;
  const s = getScale();
  for (let i = 0; i < surface.count(); i++) {
    const [w, h] = surface.size(i);
    const el = surface.el(i);
    el.style.width = `${w * s}px`;
    el.style.height = `${h * s}px`;
  }
  listeners.forEach((fn) => fn());
}

// 그려져 있던 쪽 중 화면 가까운 것만 새 해상도로 다시 그리고, 먼 것은 비트맵을 돌려준다.
// 아직 안 그려진 가까운 쪽은 IntersectionObserver가 그린다. 화면에 보이는 쪽부터 그린다.
function scheduleRedraw() {
  clearTimeout(redrawTimer);
  const s = surface;
  if (!s) return;
  // 늘어난 옛 그림이 먼저 화면에 나가도록 한 프레임 뒤에 시작한다.
  redrawTimer = window.setTimeout(() => {
    const view = pagesEl.getBoundingClientRect();
    const near: number[] = [];
    const visible: number[] = [];
    for (let i = 0; i < s.count(); i++) {
      if (!s.drawn(i)) continue;
      const r = s.el(i).getBoundingClientRect();
      if (r.bottom > view.top && r.top < view.bottom) visible.push(i);
      else if (r.bottom > view.top - view.height && r.top < view.bottom + view.height) near.push(i);
      else s.drop(i);
    }
    const queue = [...visible, ...near];
    const step = () => {
      if (surface !== s) return;
      const i = queue.shift();
      if (i === undefined) return;
      if (s.drawn(i)) s.redraw(i);
      redrawTimer = window.setTimeout(step, 0); // 쪽 하나마다 손을 놓아 터치가 밀리지 않게
    };
    step();
  }, 32);
}

// ── 손가락이 움직이는 동안의 미리 보기 ─────────────────────────
// 스크롤 상자(#pages)가 아니라 쪽 상자 하나하나에 같은 transform을 건다. 쪽마다 기준점(transform-origin)을
// "손가락 자리 - 그 쪽의 변형 전 왼쪽 위"로 주면 모든 쪽이 한 장의 그림처럼 같이 커지고 줄어든다.
// #pages 자체를 키우면 두 가지로 화면이 비었다.
//  1) getBoundingClientRect()는 이미 걸린 transform을 반영한다. 프레임마다 다시 재서 기준점을 잡으면
//     기준점이 밀려 쪽이 화면 밖으로 날아가 검은 바탕만 남았다. → 자리는 시작할 때 한 번만 잰다.
//  2) 스크롤 상자는 자기 테두리로 내용을 자른다. 줄이면 화면 일부 크기의 상자 안에만 쪽이 보이고
//     둘레는 비었다. → 상자는 그대로 두고 안의 쪽만 움직이면 이웃 쪽이 화면을 채운다.
type PreviewPage = { el: HTMLElement; left: number; top: number };
let preview: PreviewPage[] | null = null;
const MIN_PREVIEW = 0.7; // 핀치 고무줄로 가장 작게 보일 때의 확대 배수(MIN - 0.3 언저리)

// 미리 보기에 보일 수 있는 쪽만 고른다(나머지는 transform·레이어를 만들지 않아 메모리를 아낀다).
// 지금 배수 z에서 MIN_PREVIEW까지 줄이면 화면 높이의 z/0.7배가 보이므로, 위아래로 그만큼 떨어진 쪽까지면 된다
// (두 손가락을 함께 끌어 옮기는 몫까지 넉넉히 덮는다).
function beginPreview() {
  if (!surface) return [];
  const view = pagesEl.getBoundingClientRect();
  const reach = view.height * (zoom / MIN_PREVIEW);
  const list: PreviewPage[] = [];
  for (let i = 0; i < surface.count(); i++) {
    const el = surface.el(i);
    el.style.transition = '';
    el.style.transform = '';
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height) continue; // 숨은 시트 등
    if (r.bottom < view.top - reach) continue;
    if (r.top > view.bottom + reach) break; // 쪽은 위에서 아래로 놓여 있다
    list.push({ el, left: r.left, top: r.top });
  }
  for (const p of list) p.el.style.willChange = 'transform'; // 잰 뒤에 한꺼번에(재는 동안 배치를 흔들지 않게)
  return list;
}

function clearPreview() {
  if (!preview) return;
  for (const { el } of preview) {
    el.style.transition = '';
    el.style.transform = '';
    el.style.transformOrigin = '';
    el.style.willChange = '';
  }
  preview = null;
}

/** 배율을 바꾸고 a(문서 위 자리)가 화면 (cx, cy)에 오도록 스크롤한다. */
function commit(z: number, a: Anchor | null, cx: number, cy: number) {
  zoom = Math.min(MAX, Math.max(MIN, z));
  clearPreview();
  applyBoxes();
  restoreAnchor(a, cx, cy);
  scheduleRedraw();
}

// 화면 점 (ox, oy)를 중심으로 scale배 키우고 (dx, dy)만큼 옮겨 보인다.
function setPreview(scale: number, ox: number, oy: number, dx: number, dy: number, transition = '') {
  if (!preview) preview = beginPreview();
  const tf = `translate(${dx}px, ${dy}px) scale(${scale})`;
  for (const p of preview) {
    p.el.style.transformOrigin = `${ox - p.left}px ${oy - p.top}px`;
    p.el.style.transition = transition;
    p.el.style.transform = tf;
  }
}

/** 화면 점 (cx, cy)를 중심으로 배율 z로 간다(짧은 애니메이션). 두 번 누르기와 시험용 고리에서 쓴다. */
export function zoomTo(z: number, cx: number, cy: number) {
  if (!surface || !surface.count()) return;
  const target = Math.min(MAX, Math.max(MIN, z));
  const a = anchorAt(cx, cy);
  const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (reduce) { commit(target, a, cx, cy); return; }
  setPreview(1, cx, cy, 0, 0);
  void pagesEl.offsetWidth; // 시작 상태를 확정해 전환이 걸리게 한다
  setPreview(target / zoom, cx, cy, 0, 0, 'transform 180ms cubic-bezier(0.2, 0.6, 0.35, 1)');
  const token = zoomToken;
  window.setTimeout(() => { if (token === zoomToken) commit(target, a, cx, cy); else clearPreview(); }, 190);
}

// ── 핀치 ────────────────────────────────────────────────────
type Pinch = { d0: number; z0: number; m0x: number; m0y: number; a: Anchor | null; scale: number; mx: number; my: number };
let pinch: Pinch | null = null;

const dist = (t: TouchList) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY);
const mid = (t: TouchList): [number, number] => [(t[0].clientX + t[1].clientX) / 2, (t[0].clientY + t[1].clientY) / 2];

function startPinch(e: TouchEvent) {
  const [mx, my] = mid(e.touches);
  pinch = { d0: Math.max(1, dist(e.touches)), z0: zoom, m0x: mx, m0y: my, a: anchorAt(mx, my), scale: 1, mx, my };
}

function movePinch(e: TouchEvent) {
  if (!pinch) return;
  const [mx, my] = mid(e.touches);
  // 끝에서는 살짝만 더 늘어나게(고무줄) 미리 보이고, 손을 떼면 1~4배로 돌아간다.
  const raw = (pinch.z0 * dist(e.touches)) / pinch.d0;
  const soft = raw < MIN ? MIN - (MIN - raw) * 0.3 : raw > MAX ? MAX + (raw - MAX) * 0.3 : raw;
  pinch.scale = soft / pinch.z0;
  pinch.mx = mx;
  pinch.my = my;
  setPreview(pinch.scale, pinch.m0x, pinch.m0y, mx - pinch.m0x, my - pinch.m0y);
}

function endPinch() {
  if (!pinch) return;
  const p = pinch;
  pinch = null;
  commit(p.z0 * p.scale, p.a, p.mx, p.my);
}

// ── 두 번 누르기 ────────────────────────────────────────────
type Tap = { x: number; y: number; t: number };
let tapStart: Tap | null = null;
let lastTap: Tap | null = null;
const TAP_MS = 300;
const TAP_SLOP = 12;
const DOUBLE_SLOP = 36;
const editing = () => document.body.classList.contains('editing');

pagesEl.addEventListener('touchstart', (e) => {
  if (e.touches.length >= 2) {
    tapStart = null;
    lastTap = null;
    if (!surface || !surface.count()) return;
    if (e.cancelable) e.preventDefault(); // 기본 스크롤·누름 대신 핀치로 다룬다
    if (!pinch) startPinch(e);
    return;
  }
  const t = e.touches[0];
  tapStart = { x: t.clientX, y: t.clientY, t: performance.now() };
}, { passive: false });

pagesEl.addEventListener('touchmove', (e) => {
  if (pinch && e.touches.length >= 2) {
    if (e.cancelable) e.preventDefault();
    movePinch(e);
    return;
  }
  if (tapStart) {
    const t = e.touches[0];
    if (Math.hypot(t.clientX - tapStart.x, t.clientY - tapStart.y) > TAP_SLOP) tapStart = null;
  }
}, { passive: false });

const touchEnd = (e: TouchEvent) => {
  if (pinch) {
    if (e.touches.length < 2) endPinch();
    tapStart = null;
    return;
  }
  if (e.type !== 'touchend' || e.touches.length || !tapStart) { tapStart = null; return; }
  const now = performance.now();
  const t = e.changedTouches[0];
  const tap = { x: t.clientX, y: t.clientY, t: now };
  const quick = now - tapStart.t < TAP_MS;
  tapStart = null;
  if (!quick) { lastTap = null; return; }
  if (!editing() && lastTap && now - lastTap.t < TAP_MS && Math.hypot(tap.x - lastTap.x, tap.y - lastTap.y) < DOUBLE_SLOP) {
    lastTap = null;
    if (e.cancelable) e.preventDefault();
    zoomTo(zoom > MIN + 0.01 ? MIN : DOUBLE, tap.x, tap.y);
    return;
  }
  lastTap = tap;
};
pagesEl.addEventListener('touchend', touchEnd, { passive: false });
pagesEl.addEventListener('touchcancel', touchEnd);

// iOS WebKit: 화면 전체 확대 제스처를 막는다(앱 막대·알약이 커지지 않게). 문서 핀치는 위의 touch로 다룬다.
for (const type of ['gesturestart', 'gesturechange', 'gestureend']) {
  document.addEventListener(type, (e) => e.preventDefault(), { passive: false });
}

// ── 화면 돌림·크기 바뀜 ──────────────────────────────────────
// #pages 폭이 바뀌면(가로·세로 돌림, 창 크기) 폭 맞춤을 다시 계산한다. 높이만 바뀌는 경우(키보드)는 그대로 둔다.
// 읽던 자리: 상단 막대 바로 아래 줄이 가리키던 쪽과 그 쪽 안의 비율을 지킨다.
let resizeTimer = 0;
function refitSoon() {
  clearTimeout(resizeTimer);
  resizeTimer = window.setTimeout(() => {
    const width = pagesEl.clientWidth;
    if (!surface || !surface.count() || !width || width === fittedWidth) return;
    const view = pagesEl.getBoundingClientRect();
    const top = view.top + (parseFloat(getComputedStyle(pagesEl).paddingTop) || 0);
    const cx = view.left + view.width / 2;
    const a = anchorAt(cx, top);
    computeFit();
    applyBoxes();
    restoreAnchor(a, cx, top);
    scheduleRedraw();
  }, 150);
}
// #pages 크기 감시가 기본이고, 창 크기·방향 이벤트도 같은 확인을 부른다(폭이 같으면 아무것도 하지 않는다).
new ResizeObserver(refitSoon).observe(pagesEl);
window.addEventListener('resize', refitSoon);
window.addEventListener('orientationchange', refitSoon);
