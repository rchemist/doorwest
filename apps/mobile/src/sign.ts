// 서명: 손가락으로 서명을 그리고, 이 기기에 저장해 두고, 문서에 넣는다.
// 엔진 호출 모양(insertPicture·insertPictureInCell)은 /tmp Node 프로브로 검증했다:
// getPageInfo·hitTest 좌표는 1/96in(px), 그림 크기는 HWPUNIT(1in = 7200HU).
import type { HwpDocument } from '@rhwp/core';
import { recordEdit } from './undo';
import { renderStamp, STAMP_FONTS, STAMP_WIDTH_MM, type StampFont } from './stamp';
import { extractRedInk } from './stamp-photo';
import { stampName, stampUnsupported, type StampShape } from './stamp-layout';
import { t } from './i18n.ts';
import './sign-list.css';

// 잘라낸 투명 PNG와 원래 픽셀 크기(자연 크기).
// 서명·표시(✓○✕)·도장·사진이 모두 이 모양으로 문서에 놓인다.
// wMm: 놓을 때 폭(mm). 없으면 서명 기본 30mm. desc: 그림 설명(HWP), 없으면 '서명'.
// fmt: 그림 형식. 없으면 png(서명·도장·표시). 사진은 jpg(JPEG 85%).
export type SignImage = { bytes: Uint8Array; wPx: number; hPx: number; wMm?: number; desc?: string; fmt?: 'png' | 'jpg' };
/** 그림 바이트의 Blob·미리 보기 형식. */
export const signMime = (img: Pick<SignImage, 'fmt'>) => (img.fmt === 'jpg' ? 'image/jpeg' : 'image/png');
/** 놓을 폭(HWPUNIT). 1mm = 7200/25.4 HU. */
export const placeWidthHu = (img: SignImage) => Math.round(((img.wMm ?? 30) * 7200) / 25.4);
// hitTest 결과 중 서명 자리 판정에 필요한 필드.
export type SignHit = {
  sectionIndex: number;
  paragraphIndex: number;
  charOffset: number;
  parentParaIndex?: number;
  cellPath?: { controlIndex: number; cellIndex: number; cellParaIndex: number }[];
};
export type SignDeps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
  toast: (msg: string) => void;
  // 넣기가 확정됐을 때: 화면은 문서를 눌러 자리를 정하는 배치 모드로 들어간다.
  onReady: (sign: SignImage) => void;
  // 도장 탭의 이름 칸에 미리 넣을 이름(이 문서에 고른 사람). 없으면 빈 칸.
  defaultName?: () => string;
};

const KEY_V1 = 'dw.sign.v1'; // 옛 저장(서명 하나). 옮겨 오는 데만 쓰고 값은 그대로 둔다
// 도장은 같은 목록에 PNG data URL로 들어가되 머리에 표를 달아 서명과 구별한다(놓을 크기가 다르다).
const STAMP_HEAD = 'data:image/png;dw=stamp;base64,';
const KEY_V2 = 'dw.sign.v2'; // 저장한 서명 목록: PNG data URL JSON 배열, 새 것이 앞
const MAX_SIGNS = 6;
const LONG_PRESS_MS = 550; // 미리 보기를 이만큼 꾹 누르면 지우기 모드로 들어간다
const INK = '#111113';
const LINE_W = 2.5; // 잉크 두께(CSS px)
const PAD = 8; // 자를 때 선 주변 여백(px)

// 저장소 접근이 막힌 환경에서도 그리기 자체는 되어야 한다.
const store = {
  get: (k: string) => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k: string, v: string) => { try { localStorage.setItem(k, v); } catch { /* 기억만 못 한다 */ } },
};

function dataUrlToBytes(url: string): Uint8Array {
  const bin = atob(url.slice(url.indexOf(',') + 1));
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return bytes;
}

// PNG 헤더(IHDR)의 자연 크기. 이미지 로딩 없이 바로 읽는다.
function pngSize(bytes: Uint8Array): { w: number; h: number } | null {
  if (bytes.length < 24) return null;
  const sig = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  for (let i = 0; i < 8; i++) if (bytes[i] !== sig[i]) return null;
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const w = dv.getUint32(16), h = dv.getUint32(20);
  return w > 0 && h > 0 ? { w, h } : null;
}

// 저장한 서명 하나: 원래 data URL(미리 보기용)과 검사를 마친 문서용 그림.
type Saved = { url: string; sign: SignImage };

// 저장 값 하나를 검사해 서명으로 만든다(data URL 모양, PNG 헤더, 4px 이상).
function parseSaved(url: string): Saved | null {
  const stamp = url.startsWith(STAMP_HEAD);
  if (!stamp && !url.startsWith('data:image/png;base64,')) return null;
  let bytes: Uint8Array;
  try { bytes = dataUrlToBytes(url); } catch { return null; }
  const size = pngSize(bytes);
  if (!size || size.w < 4 || size.h < 4) return null;
  const sign: SignImage = { bytes, wPx: size.w, hPx: size.h };
  if (stamp) { sign.wMm = STAMP_WIDTH_MM; sign.desc = '도장'; }
  return { url, sign };
}

// v2 목록을 읽는다. 처음 읽을 때 v2가 없으면 v1 서명 하나를 옮겨 온다(v1은 그대로 둔다).
// 깨졌거나 모양이 다른 항목은 조용히 버린다.
function readList(): Saved[] {
  const raw = store.get(KEY_V2);
  if (raw === null) return migrateV1();
  let urls: unknown;
  try { urls = JSON.parse(raw); } catch { return []; }
  if (!Array.isArray(urls)) return [];
  const list: Saved[] = [];
  for (const u of urls) {
    const s = typeof u === 'string' ? parseSaved(u) : null;
    if (s) list.push(s);
  }
  return list;
}

// v1의 서명을 v2 첫 항목으로 옮겨 적는다. v1을 지우지 않으므로 옛 값은 남는다.
function migrateV1(): Saved[] {
  const old = parseSaved(store.get(KEY_V1) ?? '');
  if (!old) return [];
  store.set(KEY_V2, JSON.stringify([old.url])); // 옮겼음을 기록(나중에 지워도 v1에서 되살아나지 않게)
  return [old];
}

// 새 서명을 제일 앞에 저장한다. 같은 그림은 중복을 없애고, 6개를 넘으면 제일 오래된 것부터 버린다.
function saveSignUrl(url: string): void {
  const urls = readList().map((s) => s.url).filter((u) => u !== url);
  urls.unshift(url);
  store.set(KEY_V2, JSON.stringify(urls.slice(0, MAX_SIGNS)));
}

function forgetSignUrl(url: string): void {
  store.set(KEY_V2, JSON.stringify(readList().map((s) => s.url).filter((u) => u !== url)));
}

// ── 문서에 넣기 ─────────────────────────────────────────────
// 폭은 img.wMm(기본 30mm), 높이는 비율 유지. 세로로 지나치게 길면 높이를 제한한다.
const MAX_H_HU = 21600; // 3인치
// offXHu: 칸 그림을 가로로 옮길 양(HWPUNIT, 칸 기준 단 왼쪽부터). 칸 안쪽에 가운데로 놓을 때 쓴다.
export function placeSignature(doc: HwpDocument, hit: SignHit, sign: SignImage, offXHu?: number): boolean {
  recordEdit(doc); // 넣기 직전의 모습을 되돌리기 대열에 남긴다
  let wHu = placeWidthHu(sign);
  let hHu = Math.round((wHu * sign.hPx) / Math.max(1, sign.wPx));
  if (hHu > MAX_H_HU) {
    hHu = MAX_H_HU;
    wHu = Math.round((MAX_H_HU * sign.wPx) / Math.max(1, sign.hPx));
  }
  try {
    const res = hit.cellPath && hit.cellPath.length
      ? JSON.parse(doc.insertPictureInCell(hit.sectionIndex, hit.parentParaIndex ?? hit.paragraphIndex, hit.charOffset, JSON.stringify(hit.cellPath), sign.bytes, wHu, hHu, sign.wPx, sign.hPx, sign.fmt ?? 'png', sign.desc ?? '서명', offXHu, undefined))
      : JSON.parse(doc.insertPicture(hit.sectionIndex, hit.paragraphIndex, hit.charOffset, '[]', sign.bytes, wHu, hHu, sign.wPx, sign.hPx, sign.fmt ?? 'png', sign.desc ?? '서명'));
    return res.ok !== false;
  } catch {
    return false;
  }
}

// ── 그리기 패드 ─────────────────────────────────────────────
type Pad = {
  el: HTMLDivElement;
  clear: () => void;
  hasInk: () => boolean;
  // 선 경계 + 8px 여백으로 잘라낸 투명 PNG. 잉크가 없으면 null.
  exportPng: () => { url: string; bytes: Uint8Array; wPx: number; hPx: number } | null;
};

function buildPad(): Pad {
  const el = document.createElement('div');
  el.className = 'sign-pad';
  const hint = document.createElement('div');
  hint.className = 'hint';
  hint.textContent = t("여기에 손가락으로 서명하세요");
  const canvas = document.createElement('canvas');
  el.append(canvas, hint);
  const ctx = canvas.getContext('2d')!;
  const dpr = Math.min(window.devicePixelRatio || 1, 3);
  let strokes: number[][][] = []; // 지나간 획들 [[x,y],…] (CSS px)
  let cur: number[][] | null = null;
  let box: { x0: number; y0: number; x1: number; y1: number } | null = null; // 잉크 경계

  // 2차 보간으로 부드럽게: 점 사이 중점을 지나며 점을 조절점으로 쓴다.
  const pathStroke = (pts: number[][]) => {
    ctx.beginPath();
    if (pts.length < 2) {
      const p = pts[0];
      ctx.moveTo(p[0], p[1]);
      ctx.lineTo(p[0] + 0.1, p[1]); // 점 하나도 선 끝모양(round)으로 보인다
    } else {
      ctx.moveTo(pts[0][0], pts[0][1]);
      for (let i = 1; i < pts.length - 1; i++) {
        ctx.quadraticCurveTo(pts[i][0], pts[i][1], (pts[i][0] + pts[i + 1][0]) / 2, (pts[i][1] + pts[i + 1][1]) / 2);
      }
      ctx.lineTo(pts[pts.length - 1][0], pts[pts.length - 1][1]);
    }
    ctx.stroke();
  };
  const redraw = () => {
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.restore();
    for (const s of strokes) pathStroke(s);
    if (cur && cur.length) pathStroke(cur);
  };
  const resize = () => {
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height) return;
    canvas.width = Math.round(r.width * dpr);
    canvas.height = Math.round(r.height * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.lineWidth = LINE_W;
    ctx.strokeStyle = INK;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    redraw();
  };
  new ResizeObserver((entries, obs) => {
    if (!el.isConnected) { obs.disconnect(); return; } // 패드가 시트에서 떨어졌으면 감시를 끝낸다
    resize();
  }).observe(el);

  const markBox = (x: number, y: number) => {
    const hw = LINE_W / 2 + 0.5;
    box = box
      ? { x0: Math.min(box.x0, x - hw), y0: Math.min(box.y0, y - hw), x1: Math.max(box.x1, x + hw), y1: Math.max(box.y1, y + hw) }
      : { x0: x - hw, y0: y - hw, x1: x + hw, y1: y + hw };
    el.classList.add('drawn');
  };
  const pos = (e: PointerEvent): number[] => {
    const r = el.getBoundingClientRect();
    return [e.clientX - r.left, e.clientY - r.top];
  };
  el.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    el.setPointerCapture(e.pointerId);
    const p = pos(e);
    cur = [p];
    markBox(p[0], p[1]);
    redraw();
  });
  el.addEventListener('pointermove', (e) => {
    if (!cur) return;
    for (const ce of e.getCoalescedEvents?.() ?? [e]) {
      const p = pos(ce);
      const l = cur[cur.length - 1];
      if (Math.abs(p[0] - l[0]) + Math.abs(p[1] - l[1]) < 1.5) continue; // 흔들림 샘플 걸러 내기
      cur.push(p);
      markBox(p[0], p[1]);
    }
    redraw();
  });
  const endStroke = () => {
    if (cur && cur.length) strokes.push(cur);
    cur = null;
  };
  el.addEventListener('pointerup', endStroke);
  el.addEventListener('pointercancel', endStroke);

  return {
    el,
    clear: () => {
      strokes = [];
      cur = null;
      box = null;
      el.classList.remove('drawn');
      redraw();
    },
    hasInk: () => box !== null,
    exportPng: () => {
      if (!box) return null;
      const cw = el.getBoundingClientRect();
      const x0 = Math.max(0, Math.floor(box.x0 - PAD));
      const y0 = Math.max(0, Math.floor(box.y0 - PAD));
      const x1 = Math.min(cw.width, Math.ceil(box.x1 + PAD));
      const y1 = Math.min(cw.height, Math.ceil(box.y1 + PAD));
      if (x1 - x0 < 8 || y1 - y0 < 8) return null;
      const out = document.createElement('canvas');
      out.width = Math.round((x1 - x0) * dpr);
      out.height = Math.round((y1 - y0) * dpr);
      out.getContext('2d')!.drawImage(canvas, x0 * dpr, y0 * dpr, (x1 - x0) * dpr, (y1 - y0) * dpr, 0, 0, out.width, out.height);
      const url = out.toDataURL('image/png');
      const bytes = dataUrlToBytes(url);
      return { url, bytes, wPx: out.width, hPx: out.height };
    },
  };
}

// ── 시트 ────────────────────────────────────────────────────
const tabsHtml = (on: 'draw' | 'stamp') =>
  `<div class="sign-tabs" role="tablist"><button role="tab" data-tab="draw" aria-selected="${on === 'draw'}">${t("손글씨")}</button><button role="tab" data-tab="stamp" aria-selected="${on === 'stamp'}">${t("도장")}</button></div>`;
// 탭을 누르면 그 탭 화면으로. 손글씨 탭은 저장한 서명이 있으면 목록, 없으면 패드.
function wireTabs(root: HTMLElement, deps: SignDeps) {
  root.querySelector('[data-tab="draw"]')!.addEventListener('click', () => openSignSheet(deps, 'draw'));
  root.querySelector('[data-tab="stamp"]')!.addEventListener('click', () => showStamp(deps));
}

const ACTIONS = () => `<div class="sign-actions"><button data-act="clear">${t("지우기")}</button><button class="primary" data-act="insert" disabled>${t("넣기")}</button></div>`;

export function openSignSheet(deps: SignDeps, tab: 'draw' | 'stamp' = 'draw'): void {
  if (tab === 'stamp') { showStamp(deps); return; }
  const saved = readList();
  if (saved.length) showSaved(deps, saved);
  else showDraw(deps);
}

// 저장한 서명이 있으면: 가로 줄의 미리 보기를 눌러 고르거나 새로 그린다. 꾹 누르면 지우기 모드.
function showSaved(deps: SignDeps, entries: Saved[]) {
  deps.openSheet(
    `<h2>${t("서명")}</h2>${tabsHtml('draw')}
     <div class="sign-strip"></div>
     <div class="sign-actions">
       <button class="primary" data-act="new">${t("새로 그리기")}</button>
       <button class="primary" data-act="done" hidden>${t("완료")}</button>
     </div>
     <p class="foot">${t("서명은 이 기기에만 저장돼요. 꾹 누르면 지울 수 있어요.")}</p>`,
    (root) => {
      wireTabs(root, deps);
      const strip = root.querySelector<HTMLDivElement>('.sign-strip')!;
      const foot = root.querySelector<HTMLElement>('.foot')!;
      const btnNew = root.querySelector<HTMLButtonElement>('[data-act="new"]')!;
      const btnDone = root.querySelector<HTMLButtonElement>('[data-act="done"]')!;
      let deleting = false;

      // 화면 낭독기용 이름표. 지우기 모드에서는 눌렀을 때 일이 바뀌므로 같이 알려 준다.
      const label = (i: number) => (deleting ? t("저장한 서명 {n} 지우기", { n: i + 1 }) : t("저장한 서명 {n}", { n: i + 1 }));
      const setDeleting = (on: boolean) => {
        deleting = on;
        strip.classList.toggle('deleting', on);
        btnNew.hidden = on;
        btnDone.hidden = !on;
        foot.hidden = on;
        for (let i = 0; i < strip.children.length; i++) strip.children[i].setAttribute('aria-label', label(i));
      };

      // 줄을 다시 그린다. 지우기 모드 중에도 남은 것의 이름표를 새로 매긴다.
      const render = () => { strip.replaceChildren(...entries.map((s, i) => thumb(s, i))); };

      const removeOne = (url: string) => {
        const i = entries.findIndex((s) => s.url === url);
        if (i < 0) return;
        entries.splice(i, 1);
        forgetSignUrl(url);
        if (!entries.length) { showDraw(deps); return; } // 마지막 하나를 지우면 그리기 패드로
        render();
      };

      // 미리 보기 버튼 하나: 눌러서 넣고, 꾹 누르면 지우기 모드(× 배지).
      const thumb = (s: Saved, i: number) => {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'sign-thumb';
        b.setAttribute('aria-label', label(i));
        const img = document.createElement('img');
        img.alt = ''; // 이름표가 있으므로 그림은 낭독하지 않는다
        img.src = s.url;
        const x = document.createElement('span');
        x.className = 'sign-x';
        x.setAttribute('aria-hidden', 'true');
        x.textContent = '×';
        b.append(img, x);
        longPress(b, () => setDeleting(true));
        b.addEventListener('click', (ev) => {
          if (deleting) {
            // 지우기 모드에서는 ×만 지운다. 꾹 누른 손을 뗄 때 오는 누름도 여기서 걸러진다.
            if ((ev.target as HTMLElement).closest('.sign-x')) removeOne(s.url);
            return;
          }
          deps.onReady(s.sign);
          deps.closeSheet();
        });
        return b;
      };

      render();
      btnDone.addEventListener('click', () => setDeleting(false));
      btnNew.addEventListener('click', () => showDraw(deps));
    },
  );
}

// 꾹 누르기: 0.55초를 버티면 알려 주고, 10px을 넘게 움직이면 취소한다.
function longPress(el: HTMLElement, onLong: () => void): void {
  let timer: number | null = null;
  let x = 0, y = 0;
  const cancel = () => { if (timer !== null) { clearTimeout(timer); timer = null; } };
  el.addEventListener('pointerdown', (e) => {
    x = e.clientX; y = e.clientY;
    cancel();
    timer = window.setTimeout(() => { timer = null; onLong(); }, LONG_PRESS_MS);
  });
  el.addEventListener('pointermove', (e) => {
    if (timer !== null && Math.hypot(e.clientX - x, e.clientY - y) > 10) cancel();
  });
  el.addEventListener('pointerup', cancel);
  el.addEventListener('pointercancel', cancel);
  el.addEventListener('contextmenu', (e) => e.preventDefault()); // 꾹 누를 때의 메뉴가 뜨지 않게 한다
}

// 빈 서명 또는 "새로 그리기": 손가락 패드.
function showDraw(deps: SignDeps) {
  deps.openSheet(
    `<h2>${t("서명")}</h2>${tabsHtml('draw')}<div class="sign-pad"></div>${ACTIONS()}`,
    (root) => {
      wireTabs(root, deps);
      const pad = buildPad();
      root.querySelector('.sign-pad')!.replaceWith(pad.el);
      const insert = root.querySelector<HTMLButtonElement>('[data-act="insert"]')!;
      root.querySelector('[data-act="clear"]')!.addEventListener('click', () => {
        pad.clear();
        insert.disabled = true;
      });
      insert.addEventListener('click', () => {
        const png = pad.exportPng();
        if (!png) return;
        saveSignUrl(png.url); // 목록 제일 앞에 새로 저장한다
        deps.onReady({ bytes: png.bytes, wPx: png.wPx, hPx: png.hPx });
        deps.closeSheet();
      });
      // 패드에는 pointerdown만 오므로, 잉크 여부는 그리기 동작 뒤에 확인한다.
      pad.el.addEventListener('pointermove', () => { insert.disabled = !pad.hasInk(); });
      pad.el.addEventListener('pointerup', () => { insert.disabled = !pad.hasInk(); });
    },
  );
}

// 도장 탭: 이름으로 만든다. 이름·모양·글꼴을 고르면 미리 보기가 바로 바뀌고, 넣으면 목록에도 저장된다.
function showStamp(deps: SignDeps) {
  const fonts = STAMP_FONTS.map((f, i) => `<button data-font="${f.id}" aria-pressed="${i === 0}">${f.label}</button>`).join('');
  deps.openSheet(
    `<h2>${t("도장")}</h2>${tabsHtml('stamp')}
     <div class="stamp-view"><img alt="${t("도장 미리 보기")}" hidden><span class="hint">${t("이름을 적으면 도장이 만들어져요")}</span></div>
     <input class="stamp-name" type="text" inputmode="text" maxlength="12" autocomplete="off" placeholder="${t("이름 (2~4자)")}" aria-label="${t("도장에 새길 이름")}">
     <div class="seg stamp-seg" data-group="shape" style="grid-template-columns:repeat(2,minmax(0,1fr))"><button data-shape="round" aria-pressed="true">${t("원형")}</button><button data-shape="square" aria-pressed="false">${t("사각")}</button></div>
     <div class="seg stamp-seg" data-group="font">${fonts}</div>
     <button type="button" class="stamp-photo" data-act="photo">${t("찍은 도장 사진에서 가져오기")}</button>
     <input type="file" accept="image/*" hidden data-act="photo-file">
     <div class="sign-actions"><button class="primary" data-act="insert" disabled>${t("넣기")}</button></div>
     <p class="foot">${t("도장 모양 이미지예요. 인감 증명을 대신하지 않아요.")}</p>`,
    (root) => {
      wireTabs(root, deps);
      const input = root.querySelector<HTMLInputElement>('.stamp-name')!;
      const img = root.querySelector<HTMLImageElement>('.stamp-view img')!;
      const hint = root.querySelector<HTMLElement>('.stamp-view .hint')!;
      const insert = root.querySelector<HTMLButtonElement>('[data-act="insert"]')!;
      let shape: StampShape = 'round';
      let font: StampFont = 'myeongjo';
      let png: Awaited<ReturnType<typeof renderStamp>> = null;
      let seq = 0;
      const refresh = async () => {
        const my = ++seq;
        // 가나·키릴 문자처럼 도장 글꼴에 없는 글자는 만들지 않고 손글씨 서명을 권한다.
        const bad = stampUnsupported(input.value);
        const r = bad.length ? null : await renderStamp(input.value, shape, font);
        if (my !== seq) return; // 더 새 입력이 있으면 이 결과는 버린다
        png = r;
        img.hidden = !r;
        hint.hidden = !!r;
        hint.textContent = bad.length
          ? t("도장으로 만들 수 없는 글자예요: {chars}. [손글씨] 탭에서 서명해 주세요", { chars: bad.slice(0, 5).join('') })
          : t("이름을 적으면 도장이 만들어져요");
        if (r) img.src = r.url;
        insert.disabled = !r;
      };
      const group = (name: string, attr: string, set: (v: string) => void) => {
        const box = root.querySelector(`[data-group="${name}"]`)!;
        box.addEventListener('click', (e) => {
          const b = (e.target as HTMLElement).closest<HTMLButtonElement>(`[${attr}]`);
          if (!b) return;
          set(b.getAttribute(attr)!);
          box.querySelectorAll('button').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
          void refresh();
        });
      };
      group('shape', 'data-shape', (v) => { shape = v as StampShape; });
      group('font', 'data-font', (v) => { font = v as StampFont; });
      input.addEventListener('input', () => { void refresh(); });
      // 사진에서 가져오기: 흰 종이에 찍은 도장 사진을 고르면 붉은 잉크만 남기고 잉크 둘레로 자른다. 사진은 기기 밖으로 나가지 않는다.
      const file = root.querySelector<HTMLInputElement>('[data-act="photo-file"]')!;
      root.querySelector('[data-act="photo"]')!.addEventListener('click', () => file.click());
      file.addEventListener('change', async () => {
        const f = file.files?.[0];
        file.value = '';
        if (!f) return;
        const my = ++seq; // 진행 중이던 이름 미리 보기가 이 결과를 덮지 않게 한다
        hint.hidden = false; img.hidden = true; hint.textContent = t("사진을 읽는 중…");
        const r = await photoStamp(f);
        if (my !== seq) return;
        if (!r) {
          hint.textContent = t("붉은 도장을 찾지 못했어요. 흰 종이에 또렷하게 다시 찍어 보세요");
          png = null; insert.disabled = true;
          return;
        }
        png = r;
        img.src = r.url; img.hidden = false; hint.hidden = true; hint.textContent = t("이름을 적으면 도장이 만들어져요");
        insert.disabled = false;
      });
      input.value = stampName(deps.defaultName?.() ?? '');
      void refresh();
      insert.addEventListener('click', () => {
        if (!png) return;
        const url = png.url.replace('data:image/png;base64,', STAMP_HEAD);
        saveSignUrl(url);
        deps.onReady({ bytes: png.bytes, wPx: png.wPx, hPx: png.hPx, wMm: STAMP_WIDTH_MM, desc: '도장' });
        deps.closeSheet();
      });
    },
  );
}

// 사진 한 장 → 붉은 잉크만 남긴 투명 PNG. 큰 사진은 긴 변 1000px로 줄여 처리한다(기기 안에서만).
async function photoStamp(f: File): Promise<{ url: string; bytes: Uint8Array; wPx: number; hPx: number } | null> {
  let bmp: ImageBitmap;
  try { bmp = await createImageBitmap(f, { imageOrientation: 'from-image' }); } catch { return null; }
  const k = Math.min(1, 1000 / Math.max(bmp.width, bmp.height));
  const w = Math.max(1, Math.round(bmp.width * k)), h = Math.max(1, Math.round(bmp.height * k));
  const c = document.createElement('canvas');
  c.width = w; c.height = h;
  const g = c.getContext('2d', { willReadFrequently: true })!;
  g.drawImage(bmp, 0, 0, w, h);
  bmp.close();
  const r = extractRedInk(g.getImageData(0, 0, w, h).data, w, h);
  if (!r) return null;
  const out = document.createElement('canvas');
  out.width = r.w; out.height = r.h;
  out.getContext('2d')!.putImageData(new ImageData(new Uint8ClampedArray(r.rgba), r.w, r.h), 0, 0);
  const url = out.toDataURL('image/png');
  return { url, bytes: dataUrlToBytes(url), wPx: r.w, hPx: r.h };
}
