// PPTX 보기·고치기(도어웨스트 자체 엔진): crates/dw-pptx(Rust → wasm)가 슬라이드 한 장의 그리기 목록·자리·글줄을 만들고,
// 여기서는 화면 흐름(쪽·지연 그리기·비트맵 비우기)과 캔버스 그리기(pptx-draw.ts)만 맡는다. 계약은 office-types.ts의 OfficeDoc·OfficeEdit.
// 쪽 단위(배율 1) = 슬라이드 원래 크기(EMU / 9525, 96dpi px). 화면 배율은 root.dataset.scale로 알린다.
import type { OfficeDoc, OfficeEdit, OfficeSpot, OfficeUi } from './office-types';
import { t } from './i18n.ts';
import { backingScale, setSurface } from './zoom';
import { loadPptxCharts, loadPptxCore } from './pptx-core';
import type { PptxDeck as Deck } from '../gen/dw-pptx/dw_pptx.js';
import type { PptxCharts } from '../gen/dw-pptx-charts/dw_pptx_charts.js';
import { drawPptx, type ChartSlot, type DisplayList } from './pptx-draw';
import { drawChartLayout, pickChart, type ChartEntry } from './pptx-chart-draw';
import { createMeasurer, type PptxMeasurer } from './pptx-measure';
import { findRects, type FindLine, type Rect } from './pptx-find';
import { hitSpot, type SpotGeom } from './pptx-spots';

type View = { el: HTMLDivElement; canvas: HTMLCanvasElement | null; drawn: boolean; seq: number };

const EMU_PER_PX = 9525;
/** 다시 쓰려고 들고 있는 그리기 목록 수(화면 근처 장 몇 개). */
const DL_KEEP = 6;

// 문서 글자에 쓰인 대체 글꼴 부분 집합(unicode-range)을 미리 받아 둔다. 늦게 오면 잰 폭과 그린 폭이 어긋난다.
async function preloadFonts(deck: Deck): Promise<void> {
  if (!document.fonts?.load) return;
  let chars = '';
  try { chars = deck.charset(); } catch { /* 글자 집합을 못 받아도 기본 글자로 받는다 */ }
  const text = Array.from(new Set(chars + '0123456789가나다ABCabc')).join('');
  const faces = ['16px "Noto Sans KR"', 'bold 16px "Noto Sans KR"', '16px "Noto Serif KR"', 'bold 16px "Noto Serif KR"'];
  await Promise.all(faces.map((f) => document.fonts.load(f, text).catch(() => [])));
}

// 빠진 효과는 한 번만 기록한다.
const logged = new Set<string>();
const once = (what: string, detail?: unknown): void => {
  if (logged.has(what)) return;
  logged.add(what);
  console.warn(`S0 pptx skipped: ${what}`, detail ?? '');
};

const MIME: Record<string, string> = { svg: 'image/svg+xml', jpg: 'image/jpeg', jpeg: 'image/jpeg', emf: 'image/x-emf', wmf: 'image/x-wmf' };

/** 그리기 목록이 이름하는 그림 조각(`ppt/…` 파트 경로). */
function mediaOf(dl: DisplayList): string[] {
  const out = new Set<string>();
  const walk = (v: unknown, depth: number): void => {
    if (depth > 8) return;
    if (typeof v === 'string') { if (/^ppt\/.+\.[a-z0-9]+$/i.test(v)) out.add(v); return; }
    if (Array.isArray(v)) for (const x of v) walk(x, depth + 1);
  };
  walk(dl.c, 0);
  return [...out];
}

export async function open(root: HTMLElement, bytes: Uint8Array, ui: OfficeUi): Promise<OfficeDoc> {
  const kb = Math.max(1, bytes.length / 1024);
  await ui.loadStep(2, 0.72, Math.min(8000, 300 + kb * 0.4) * 1.15);
  const t0 = performance.now();
  const core = await loadPptxCore();
  const deck = core.PptxDeck.open(bytes);
  const t1 = performance.now();
  const count = deck.slide_count();
  const [cx, cy] = deck.slide_size();
  const natW = cx / EMU_PER_PX;
  const natH = cy / EMU_PER_PX;
  if (!count || !(natW > 0) || !(natH > 0)) { deck.free(); throw new Error(t("슬라이드가 없어요")); }

  await ui.loadStep(3, 0.96, Math.min(4000, 200 + count * 20) * 1.15, count);
  await preloadFonts(deck);
  const measurer: PptxMeasurer = createMeasurer();
  measurer.reset(); // 글꼴이 들어온 뒤라 지난 폭은 버린다.

  let closed = false;
  /** 고치기로 글이 바뀐 슬라이드: 자동 맞춤(normAutofit)을 다시 계산해 그린다. */
  const edited = new Set<number>();

  // ── 슬라이드별 계산 결과(고치면 그 장만 비운다) ───────────────────────────────
  const dls = new Map<number, DisplayList | null>();
  const spotLists = new Map<number, SpotGeom[]>();
  const lineLists = new Map<number, FindLine[]>();
  const chartLists = new Map<number, Promise<ChartEntry[]>>();
  /** 자리 id → 지금 글자(되돌리기·같은 글자 거르기용). */
  const known = new Map<string, string>();

  const displayList = (i: number, keep = true): DisplayList | null => {
    if (keep && dls.has(i)) {
      const hit = dls.get(i)!;
      dls.delete(i);
      dls.set(i, hit); // 가장 최근으로
      return hit;
    }
    let dl: DisplayList | null = null;
    try {
      dl = JSON.parse(deck.display_list(i, measurer, edited.has(i))) as DisplayList;
    } catch (e) {
      once(`slide ${i + 1} failed to build`, e);
    }
    if (keep) {
      dls.set(i, dl);
      if (dls.size > DL_KEEP) dls.delete(dls.keys().next().value as number);
    }
    return dl;
  };

  const spotsOf = (i: number): SpotGeom[] => {
    let s = spotLists.get(i);
    if (!s) {
      try { s = JSON.parse(deck.spots_geom(i, measurer, edited.has(i))) as SpotGeom[]; } catch (e) { once(`slide ${i + 1} spots failed`, e); s = []; }
      for (const g of s) known.set(g.id, g.text);
      spotLists.set(i, s);
    }
    return s;
  };

  const linesOf = (i: number): FindLine[] => {
    let l = lineLists.get(i);
    if (!l) {
      try { l = JSON.parse(deck.find_lines(i, measurer, edited.has(i))) as FindLine[]; } catch (e) { once(`slide ${i + 1} find lines failed`, e); l = []; }
      lineLists.set(i, l);
    }
    return l;
  };

  // ── 그림 ────────────────────────────────────────────────────────────────
  const urls: string[] = [];
  const pics = new Map<string, Promise<HTMLImageElement | null>>();
  const ready = new Map<string, HTMLImageElement>();
  const picture = (part: string): Promise<HTMLImageElement | null> => {
    let p = pics.get(part);
    if (!p) {
      p = new Promise<HTMLImageElement | null>((res) => {
        let data: Uint8Array;
        try { data = deck.media(part); } catch { res(null); return; }
        const ext = (part.split('.').pop() ?? '').toLowerCase();
        const url = URL.createObjectURL(new Blob([data as BlobPart], { type: MIME[ext] ?? `image/${ext}` }));
        urls.push(url);
        const im = new Image();
        im.onload = () => res(im.naturalWidth ? im : null);
        im.onerror = () => { once('picture format (EMF/WMF/TIFF)'); res(null); };
        im.src = url;
      }).then((im) => { if (im) ready.set(part, im); return im; });
      pics.set(part, p);
    }
    return p;
  };

  // ── 차트: 차트가 있는 슬라이드에서만 차트 wasm을 불러온다 ───────────────────────
  let charts: PptxCharts | null = null;
  const chartsOf = (i: number): Promise<ChartEntry[]> => {
    let p = chartLists.get(i);
    if (!p) {
      p = (async () => {
        try {
          if (closed || deck.slide_chart_count(i) === 0) return [];
          const mod = await loadPptxCharts();
          if (closed) return [];
          charts ??= mod.PptxCharts.open(bytes);
          return JSON.parse(charts.layout_slide(i, measurer)) as ChartEntry[];
        } catch (e) {
          once('charts failed to load', e);
          return [];
        }
      })();
      chartLists.set(i, p);
    }
    return p;
  };

  /** 슬라이드 하나를 `g`(배율 1 좌표계로 맞춰 둔 격자)에 그린다. 그림·차트는 그리기 전에 다 기다린다. */
  async function prepare(i: number, keep = true): Promise<{ dl: DisplayList | null; list: ChartEntry[] }> {
    const dl = closed ? null : displayList(i, keep);
    if (!dl) return { dl, list: [] };
    const hasChart = dl.c.some((c) => c[0] === 'C');
    const [list] = await Promise.all([hasChart ? chartsOf(i) : Promise.resolve([] as ChartEntry[]), Promise.all(mediaOf(dl).map(picture))]);
    return { dl, list };
  }

  function paint(g: CanvasRenderingContext2D, dl: DisplayList | null, list: ChartEntry[]): void {
    g.fillStyle = '#ffffff';
    g.fillRect(0, 0, natW, natH);
    if (!dl) return;
    try {
      drawPptx(g, dl, {
        image: (m) => ready.get(m) ?? null,
        drawChart: (slot: ChartSlot, ctx) => {
          const e = pickChart(list, slot.id, slot.index);
          if (e) drawChartLayout(ctx, e.chart, once);
          else once('chart');
        },
        onSkip: once,
      });
    } catch (e) {
      once('slide draw failed', e);
    }
  }

  // ── 쪽 ──────────────────────────────────────────────────────────────────
  let views: View[] = [];
  let scale = 1;
  let observer: IntersectionObserver | null = null;
  const printUrls: string[] = [];

  async function drawPage(i: number): Promise<void> {
    const v = views[i];
    if (!v || v.drawn || closed) return;
    v.drawn = true;
    const seq = ++v.seq;
    const { dl, list } = await prepare(i);
    if (seq !== v.seq || closed) return; // 기다리는 동안 멀어졌거나 다시 그려지는 중이다.
    // 백업 배율은 PDF와 같은 상한(zoom.ts backingScale: 화면 배율 × 기기 픽셀 비율, 한 장 픽셀 수 상한).
    const bs = backingScale(natW, natH);
    const canvas = v.canvas ?? document.createElement('canvas');
    canvas.width = Math.max(1, Math.floor(natW * bs));
    canvas.height = Math.max(1, Math.floor(natH * bs));
    canvas.style.cssText = 'display:block;width:100%;height:100%';
    if (!v.canvas) { v.el.appendChild(canvas); v.canvas = canvas; }
    const g = canvas.getContext('2d');
    if (!g) return;
    g.setTransform(canvas.width / natW, 0, 0, canvas.height / natH, 0, 0);
    paint(g, dl, list);
  }

  function dropPage(i: number): void {
    const v = views[i];
    if (!v) return;
    v.seq++;
    v.drawn = false;
    if (!v.canvas) return;
    v.canvas.width = 0;
    v.canvas.height = 0;
  }

  // 확대·돌림 때 zoom.ts가 쪽 상자 크기를 바꾸고, 그려져 있던 화면 근처 장을 새 배율로 다시 그리게 한다.
  const surface = {
    count: () => views.length,
    el: (i: number) => views[i].el,
    size: (_i: number): [number, number] => [natW, natH],
    drawn: (i: number) => views[i].drawn,
    redraw: (i: number) => { views[i].seq++; views[i].drawn = false; void drawPage(i); },
    drop: dropPage,
  };

  // 쪽 상자를 만든다. 배율(폭 맞춤 × 확대 배수)은 zoom.ts가 정한다(HWP·PDF와 같은 폭 규칙).
  function layout(): void {
    observer?.disconnect();
    for (const v of views) if (v.canvas) { v.canvas.width = 0; v.canvas.height = 0; }
    root.replaceChildren();
    views = [];
    setSurface(surface, natW);
    scale = ui.cssScale();
    root.dataset.scale = String(scale);
    views = Array.from({ length: count }, (_, i) => {
      const el = document.createElement('div');
      el.className = 'page';
      el.dataset.page = String(i);
      el.style.width = `${natW * scale}px`;
      el.style.height = `${natH * scale}px`;
      root.appendChild(el);
      return { el, canvas: null, drawn: false, seq: 0 };
    });
    observer = new IntersectionObserver((entries) => {
      for (const e of entries) {
        const i = Number((e.target as HTMLElement).dataset.page);
        if (e.isIntersecting) void drawPage(i); else dropPage(i);
      }
    }, { root, rootMargin: '100% 0px' });
    views.forEach((v) => observer!.observe(v.el));
  }

  layout();
  await drawPage(0);
  const t2 = performance.now();
  console.log(`S0 pptx-dw parse=${Math.round(t1 - t0)}ms layout+slide0=${Math.round(t2 - t1)}ms slides=${count} bytes=${bytes.length}`);

  const revokePrint = (): void => { for (const u of printUrls.splice(0)) URL.revokeObjectURL(u); };

  // 바뀐 슬라이드만 계산 결과를 비우고, 화면에 그려져 있으면 다시 그린다.
  const refresh = (i: number): void => {
    edited.add(i);
    dls.delete(i);
    spotLists.delete(i);
    lineLists.delete(i);
    const v = views[i];
    if (v?.drawn) surface.redraw(i);
  };

  // ── 찾기 폭 재기 ──────────────────────────────────────────────────────────
  const widthCtx = document.createElement('canvas').getContext('2d');
  const width = (font: string, text: string): number => {
    if (!widthCtx) return 0;
    widthCtx.font = font;
    return widthCtx.measureText(text).width;
  };

  const edit: OfficeEdit = {
    hit(page, x, y): OfficeSpot | null {
      if (closed || page < 0 || page >= count) return null;
      return hitSpot(spotsOf(page), x, y);
    },
    setText(id, text) {
      if (closed) return;
      // 글상자의 문단 하나는 한 줄로 고친다(줄바꿈은 띄어쓰기). 표 칸은 줄마다 문단이다.
      const next = id.includes('/c') ? text : text.replace(/[\r\n]+/g, ' ');
      if (known.get(id) === next) return;
      try {
        refresh(deck.set_text(id, next));
        known.set(id, next);
      } catch (e) {
        once('set_text failed', e); // 잠긴 문단(필드·수식)이거나 없어진 자리
      }
    },
    replaceAll(q, r) {
      if (!q || closed) return 0;
      const res = deck.replace_all(q, r, false);
      for (const i of Array.from(res).slice(1)) refresh(i);
      known.clear();
      return res[0] ?? 0;
    },
    async save() {
      const out = deck.save();
      // 저장한 내용을 원본으로 굳힌다(다음 저장이 같은 패치를 되풀이하지 않게).
      deck.commit();
      return out;
    },
  };

  return {
    pages: count,
    edit,

    search(q: string) {
      const out: { page: number; rects: Rect[] }[] = [];
      if (!q.trim() || closed) return out;
      for (let i = 0; i < count; i++) {
        for (const r of findRects(linesOf(i), q, width)) out.push({ page: i, rects: [r] });
      }
      return out;
    },

    // 장마다 2배로 다시 그려 <img>로 돌려준다. 크기는 data-w/data-h(배율 1의 CSS px, 96dpi)로 알린다.
    async printPages() {
      revokePrint();
      const out: HTMLElement[] = [];
      const k = 2;
      for (let i = 0; i < count; i++) {
        const cv = document.createElement('canvas');
        cv.width = Math.round(natW * k);
        cv.height = Math.round(natH * k);
        const g = cv.getContext('2d')!;
        g.setTransform(k, 0, 0, k, 0, 0);
        try {
          const { dl, list } = await prepare(i, false);
          paint(g, dl, list);
        } catch (e) {
          once('print slide draw failed', e);
          g.fillStyle = '#ffffff';
          g.fillRect(0, 0, natW, natH);
        }
        const blob = await new Promise<Blob | null>((res) => cv.toBlob(res, 'image/png'));
        cv.width = 0; cv.height = 0;
        const img = document.createElement('img');
        img.alt = t("{n}번 슬라이드", { n: i + 1 });
        img.width = Math.round(natW);
        img.height = Math.round(natH);
        img.dataset.w = String(natW);
        img.dataset.h = String(natH);
        img.style.cssText = 'display:block;width:100%;height:auto';
        if (blob) {
          const u = URL.createObjectURL(blob);
          printUrls.push(u);
          img.src = u;
          await img.decode().catch(() => {});
        }
        out.push(img);
        if (i % 4 === 3) await new Promise((r) => setTimeout(r, 0)); // 큰 문서에서 화면이 멈추지 않게.
      }
      return out;
    },

    // 쪽 상자 크기와 다시 그리기는 zoom.ts가 surface로 맡는다. 여기서는 배율만 따라 적는다.
    relayout() {
      if (closed) return;
      scale = ui.cssScale();
      root.dataset.scale = String(scale);
    },

    close() {
      if (closed) return;
      closed = true;
      observer?.disconnect();
      observer = null;
      for (const v of views) if (v.canvas) { v.canvas.width = 0; v.canvas.height = 0; }
      views = [];
      root.replaceChildren();
      delete root.dataset.scale;
      for (const u of urls.splice(0)) URL.revokeObjectURL(u);
      revokePrint();
      dls.clear(); spotLists.clear(); lineLists.clear(); chartLists.clear(); pics.clear(); ready.clear();
      charts?.free();
      charts = null;
      deck.free();
    },
  };
}
