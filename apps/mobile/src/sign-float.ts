// 서명을 종이 위에 띄워 놓기(HWP·HWPX): 글자처럼 줄에 끼우지 않고 "글 앞으로" 놓아 본문 배치를 바꾸지 않는다.
// 엔진 호출 모양은 /tmp Node 프로브로 검증했다:
// - 본문 문단에 insertPicture('[]') 후 setPictureProperties로 treatAsChar=false, textWrap=InFrontOfText,
//   horzRelTo·vertRelTo=Paper, horzOffset·vertOffset(종이 왼쪽 위 기준 HWPUNIT)을 주면
//   저장(exportHwp·exportHwpx) → 다시 열기 뒤에도 같은 자리에 있고 본문 글자 위치는 그대로다.
// - 기준 문단이 여러 쪽에 걸친 표 문단이면 그림이 다른 쪽에 그려지고 글자가 밀린다(엔진 동작).
//   그래서 넣은 뒤 "그 쪽에 그려졌는지·그 쪽 글자가 그대로인지"를 확인하고, 아니면 빼고 다음 문단을 쓴다.
// 화면에서는 고르기 틀(끌어 옮기기·모서리로 크기 바꾸기·×로 빼기)을 쪽 위에 얹는다.
import type { HwpDocument } from '@rhwp/core';
import { placeWidthHu, type SignImage } from './sign';
import { recordEdit } from './undo';
import { t } from './i18n.ts';

export type FloatDeps = {
  getDoc: () => HwpDocument | null;
  getScale: () => number; // 쪽 좌표(1/96in) → 화면 CSS px 배율
  refresh: () => void; // 문서가 바뀐 뒤 다시 그리기(쪽수가 바뀌면 전체 배치)
  changed: () => void; // 고친 내용 있음 표시
  toast: (msg: string) => void;
};
// 띄운 서명 하나의 자리: 엔진 컨트롤 주소 + 그려진 쪽.
type Ref = { sec: number; para: number; ctrl: number; page: number };
type Rect = { x: number; y: number; w: number; h: number }; // 쪽 좌표(px)

const DESC = '서명'; // 기본 그림 설명.
// 다시 고를 때 우리가 놓은 그림을 알아보는 설명들(서명·표시·도장·사진).
const OURS = new Set(['서명', '표시', '도장', '사진']);
const HU_PER_PX = 75; // 7200HU/in ÷ 96px/in
const MAX_H_HU = 21600; // 높이 3인치 상한
const MIN_W_PX = 24; // 크기를 줄일 때 하한
const MAX_TRIES = 4; // 기준 문단 후보를 넣어 보는 최대 횟수

let deps: FloatDeps;
export function initSignFloat(d: FloatDeps): void { deps = d; }

// ── 좌표 변환: 이 모듈의 좌표 계산은 모두 여기를 거친다(확대 배율이 바뀌어도 한 곳만 고친다). ──
const coords = {
  toCss: (v: number) => v * deps.getScale(),
  // 화면 이동량(CSS px) → 쪽 좌표 이동량
  fromCss: (v: number) => v / deps.getScale(),
  toHu: (px: number) => Math.round(px * HU_PER_PX),
  fromHu: (hu: number) => hu / HU_PER_PX,
};

const pageEl = (page: number) => document.querySelector<HTMLElement>(`#pages .page[data-page="${page}"]`);

function pageSize(doc: HwpDocument, page: number): { w: number; h: number } {
  const info = JSON.parse(doc.getPageInfo(page));
  return { w: info.width, h: info.height };
}

// 쪽에 그려진 그림 컨트롤의 자리(쪽 좌표). 없으면 null.
function findRect(doc: HwpDocument, ref: Ref): Rect | null {
  const L = JSON.parse(doc.getPageControlLayout(ref.page));
  const c = (L.controls ?? []).find((k: any) => k.type === 'image' && k.secIdx === ref.sec && k.paraIdx === ref.para && k.controlIdx === ref.ctrl);
  return c ? { x: c.x, y: c.y, w: c.w, h: c.h } : null;
}

const textOf = (doc: HwpDocument, page: number) =>
  JSON.stringify((JSON.parse(doc.getPageTextLayout(page)).runs ?? []).map((r: any) => [r.text, r.x, r.y]));

// 기준 문단 후보: 누른 자리의 본문 문단(표 안이면 표를 품은 문단)부터 앞뒤로, 그 쪽에서 시작하는 문단.
// 표를 품은 문단은 표가 여러 쪽에 걸치면 그림이 다른 쪽에 그려지므로 뒤로 미룬다(넣어 보기 한 번이 수백 ms다).
function anchorCandidates(doc: HwpDocument, sec: number, page: number, first: number): number[] {
  const near: number[] = [];
  const n = doc.getParagraphCount(sec);
  const onPage = (p: number) => {
    try { return JSON.parse(doc.getPageOfPosition(sec, p)).page === page; } catch { return false; }
  };
  for (let d = 0; d < 60 && near.length < MAX_TRIES * 2; d++) {
    for (const p of d === 0 ? [first] : [first - d, first + d]) {
      if (p >= 0 && p < n && onPage(p) && !near.includes(p)) near.push(p);
    }
  }
  let tables = new Set<number>();
  try {
    const L = JSON.parse(doc.getPageControlLayout(page));
    tables = new Set((L.controls ?? []).filter((k: any) => k.type === 'table' && k.secIdx === sec).map((k: any) => k.paraIdx));
  } catch { /* 모르면 거리 순서대로 */ }
  return [...near.filter((p) => !tables.has(p)), ...near.filter((p) => tables.has(p))].slice(0, MAX_TRIES);
}

// 엔진 호출은 화면을 붙잡는다(문서 전체를 다시 짠다). 진행 카드를 먼저 그려 놓고 일한다.
// 막대는 예상 시간 동안 차오르는 CSS 전환이라 화면이 붙잡혀 있어도 움직인다.
async function withBusy<T>(line: string, expectMs: number, work: () => T): Promise<T> {
  const wrap = document.createElement('div');
  wrap.className = 'sign-busy';
  wrap.innerHTML = `<div class="load-card" role="status" aria-live="polite">
      <p class="lc-line">${line}</p><div class="lc-bar"><span></span></div></div>`;
  document.body.appendChild(wrap);
  const bar = wrap.querySelector<HTMLElement>('.lc-bar span')!;
  await new Promise<void>((r) => requestAnimationFrame(() => {
    bar.style.transitionDuration = `${expectMs}ms`;
    bar.style.transform = 'scaleX(0.9)';
    requestAnimationFrame(() => setTimeout(r, 0)); // 카드와 전환 시작이 화면에 나간 뒤 일한다
  }));
  try { return work(); } finally { wrap.remove(); }
}

// 누른 자리(쪽 좌표)를 가운데로 서명을 띄워 넣는다. 본문을 건드리지 않는 기준 문단을 못 찾으면 null
// (부르는 쪽은 예전처럼 글자 자리에 넣는다). 넣기 직전 모습은 되돌리기 대열에 남긴다.
export function placeFloatingSign(doc: HwpDocument, page: number, x: number, y: number, sign: SignImage): Promise<boolean> {
  return withBusy(t("서명을 놓는 중"), 1500, () => placeNow(doc, page, x, y, sign));
}

function placeNow(doc: HwpDocument, page: number, x: number, y: number, sign: SignImage): boolean {
  const hit = JSON.parse(doc.hitTest(page, x, y));
  const sec: number = hit.sectionIndex ?? 0;
  const first: number = hit.cellPath?.length ? hit.parentParaIndex ?? hit.paragraphIndex : hit.paragraphIndex;
  let wHu = placeWidthHu(sign);
  let hHu = Math.round((wHu * sign.hPx) / Math.max(1, sign.wPx));
  if (hHu > MAX_H_HU) { hHu = MAX_H_HU; wHu = Math.round((MAX_H_HU * sign.wPx) / Math.max(1, sign.hPx)); }
  const size = pageSize(doc, page);
  const w = coords.fromHu(wHu), h = coords.fromHu(hHu);
  const left = Math.min(Math.max(0, x - w / 2), Math.max(0, size.w - w));
  const top = Math.min(Math.max(0, y - h / 2), Math.max(0, size.h - h));
  const pages = doc.pageCount();
  const before = textOf(doc, page);
  let recorded = false;
  for (const para of anchorCandidates(doc, sec, page, first)) {
    if (!recorded) { recordEdit(doc); recorded = true; }
    let res: any;
    try {
      res = JSON.parse(doc.insertPicture(sec, para, 0, '[]', sign.bytes, wHu, hHu, sign.wPx, sign.hPx, sign.fmt ?? 'png', sign.desc ?? DESC));
    } catch { continue; }
    if (res.ok === false) continue;
    const ref: Ref = { sec, para: res.paraIdx, ctrl: res.controlIdx, page };
    try {
      doc.setPictureProperties(sec, ref.para, ref.ctrl, JSON.stringify({
        treatAsChar: false, textWrap: 'InFrontOfText', horzRelTo: 'Paper', vertRelTo: 'Paper',
        horzAlign: 'Left', vertAlign: 'Top', horzOffset: coords.toHu(left), vertOffset: coords.toHu(top),
        allowOverlap: true, restrictInPage: false,
      }));
    } catch {
      // 자리를 못 정했으면 글자처럼 줄에 끼워진 채 남지 않게 빼고 다음 문단으로.
      try { doc.deletePictureControl(sec, ref.para, ref.ctrl); } catch { /* 지우기 실패는 아래 확인에 맡긴다 */ }
      continue;
    }
    if (doc.pageCount() === pages && findRect(doc, ref) && textOf(doc, page) === before) {
      deps.refresh();
      select(ref);
      return true;
    }
    // 다른 쪽에 그려졌거나 본문이 밀렸다: 이 후보는 빼고 다음 문단으로.
    try { doc.deletePictureControl(sec, ref.para, ref.ctrl); } catch { /* 지우기 실패는 아래 쪽수 확인에 맡긴다 */ }
  }
  return false;
}

// ── 고르기 틀 ────────────────────────────────────────────────
let sel: { ref: Rect & Ref; el: HTMLDivElement; url: string } | null = null;

export const hasSignSelection = () => sel !== null;

export function deselectSign(): void {
  if (!sel) return;
  sel.el.remove();
  URL.revokeObjectURL(sel.url);
  sel = null;
}

// 쪽을 눌렀을 때 그 자리에 띄운 서명이 있으면 고른다.
export function selectSignAt(page: number, x: number, y: number): boolean {
  const doc = deps.getDoc();
  if (!doc) return false;
  let L: any;
  try { L = JSON.parse(doc.getPageControlLayout(page)); } catch { return false; }
  const hits = (L.controls ?? []).filter((k: any) => k.type === 'image' && k.wrap === 'inFrontOfText'
    && x >= k.x && x <= k.x + k.w && y >= k.y && y <= k.y + k.h);
  for (const k of hits.reverse()) { // 위에 그려진 것부터
    try {
      const p = JSON.parse(doc.getPictureProperties(k.secIdx, k.paraIdx, k.controlIdx));
      if (!OURS.has(p.description)) continue;
    } catch { continue; }
    select({ sec: k.secIdx, para: k.paraIdx, ctrl: k.controlIdx, page });
    return true;
  }
  return false;
}

function place(el: HTMLElement, r: Rect) {
  el.style.left = `${coords.toCss(r.x)}px`;
  el.style.top = `${coords.toCss(r.y)}px`;
  el.style.width = `${coords.toCss(r.w)}px`;
  el.style.height = `${coords.toCss(r.h)}px`;
}

function select(ref: Ref) {
  deselectSign();
  const doc = deps.getDoc();
  const host = pageEl(ref.page);
  if (!doc || !host) return;
  const rect = findRect(doc, ref);
  if (!rect) return;
  let url = '';
  try {
    const bytes = doc.getControlImageData(ref.sec, ref.para, '[]', ref.ctrl);
    url = URL.createObjectURL(new Blob([bytes as BlobPart], { type: bytes[0] === 0xff && bytes[1] === 0xd8 ? 'image/jpeg' : 'image/png' }));
  } catch { /* 미리보기 없이 틀만 보인다 */ }
  const el = document.createElement('div');
  el.className = 'sign-float';
  el.innerHTML = `<img alt="" ${url ? `src="${url}"` : ''}><span class="hit"></span>
    <button type="button" class="sign-float-x" aria-label="${t("서명 빼기")}">×</button>
    <span class="sign-float-grip" aria-label="${t("크기 바꾸기")}"></span>`;
  host.appendChild(el);
  sel = { ref: { ...ref, ...rect }, el, url };
  place(el, rect);
  wire(sel);
}

// 끌기 한 번(누르고 떼기)·크기 바꾸기 한 번이 되돌리기 한 칸이다. 끄는 동안에는 틀 안에 서명을
// 비춰 보이고, 손을 떼면 엔진에 자리·크기를 적고 다시 그린다.
function wire(s: NonNullable<typeof sel>) {
  const { el } = s;
  const grip = el.querySelector<HTMLElement>('.sign-float-grip')!;
  el.addEventListener('click', (e) => e.stopPropagation()); // 틀을 눌러도 아래 칸이 열리지 않게
  el.querySelector('.sign-float-x')!.addEventListener('click', (e) => {
    e.stopPropagation();
    const doc = deps.getDoc();
    if (!doc) return;
    recordEdit(doc);
    void withBusy(t("서명을 빼는 중"), 600, () => doc.deletePictureControl(s.ref.sec, s.ref.para, s.ref.ctrl)).then(() => {
      deselectSign();
      deps.refresh();
      deps.changed();
    }, () => deps.toast(t("서명을 빼지 못했어요")));
  });
  let start: { cx: number; cy: number; r: Rect; resize: boolean } | null = null;
  let cur: Rect = { x: s.ref.x, y: s.ref.y, w: s.ref.w, h: s.ref.h };
  const down = (resize: boolean) => (e: PointerEvent) => {
    if ((e.target as HTMLElement).classList.contains('sign-float-x')) return;
    e.preventDefault();
    e.stopPropagation();
    el.setPointerCapture(e.pointerId);
    start = { cx: e.clientX, cy: e.clientY, r: { ...cur }, resize };
    el.classList.add('dragging');
  };
  grip.addEventListener('pointerdown', down(true));
  el.addEventListener('pointerdown', down(false));
  el.addEventListener('pointermove', (e) => {
    const doc = deps.getDoc();
    if (!start || !doc) return;
    const size = pageSize(doc, s.ref.page);
    const dx = coords.fromCss(e.clientX - start.cx), dy = coords.fromCss(e.clientY - start.cy);
    const r = start.r;
    if (start.resize) {
      // 비율을 지키며 오른쪽 아래 모서리를 끈다. 쪽 밖으로 나가지 않게 막는다.
      const ratio = r.h / Math.max(1, r.w);
      let w = Math.max(MIN_W_PX, r.w + Math.max(dx, dy / Math.max(0.01, ratio)));
      w = Math.min(w, size.w - r.x, (size.h - r.y) / Math.max(0.01, ratio));
      cur = { x: r.x, y: r.y, w, h: w * ratio };
    } else {
      cur = {
        x: Math.min(Math.max(0, r.x + dx), Math.max(0, size.w - r.w)),
        y: Math.min(Math.max(0, r.y + dy), Math.max(0, size.h - r.h)),
        w: r.w, h: r.h,
      };
    }
    place(el, cur);
  });
  const end = async () => {
    if (!start) return;
    const was = start;
    start = null;
    el.classList.remove('dragging');
    const doc = deps.getDoc();
    const r = was.r;
    if (!doc || (cur.x === r.x && cur.y === r.y && cur.w === r.w)) return;
    recordEdit(doc);
    const props = was.resize
      ? { width: coords.toHu(cur.w), height: coords.toHu(cur.h) }
      : { horzOffset: coords.toHu(cur.x), vertOffset: coords.toHu(cur.y) };
    try {
      await withBusy(was.resize ? t("크기를 바꾸는 중") : t("서명을 옮기는 중"), 600, () =>
        doc.setPictureProperties(s.ref.sec, s.ref.para, s.ref.ctrl, JSON.stringify(props)));
    } catch {
      deps.toast(t("서명을 옮기지 못했어요"));
      cur = { ...r };
      place(el, cur);
      return;
    }
    deps.refresh();
    deps.changed();
    // 엔진이 그린 실제 자리에 틀을 다시 맞춘다(다시 그리기로 쪽이 새로 놓였으면 새 쪽에 붙인다).
    const ref: Ref = { sec: s.ref.sec, para: s.ref.para, ctrl: s.ref.ctrl, page: s.ref.page };
    if (!el.isConnected) { select(ref); return; }
    const real = findRect(doc, ref);
    if (real) { cur = real; Object.assign(s.ref, real); place(el, real); }
  };
  el.addEventListener('pointerup', () => void end());
  el.addEventListener('pointercancel', () => void end());
}
