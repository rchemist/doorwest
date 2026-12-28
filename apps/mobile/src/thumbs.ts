// 썸네일: 문서 첫 쪽을 긴 변 240px JPEG(품질 0.7)로 docs/<id>/thumb.jpg에 둔다.
// - 목록 행 왼쪽에 그릴 그림 주소는 thumbUrl(메타 thumb 값으로 캐시).
// - 문서를 열어 첫 쪽을 그린 뒤 한가할 때 thumbAfterFirstPage가 그 캔버스를 그대로 저장한다.
// - 저장해 내용이 바뀌면 thumbAfterSave가 다시 만든다(호출은 docs.ts 메타·뷰어 모듈이 한다).
// - 아직 썸네일이 없는 문서는 startThumbBackfill이 한가할 때 뒤에서 하나씩 렌더링한다.
// UI 문자열 없음. Rust save_thumb/read_thumb 래퍼는 docs.ts(W1)가 둔다.
import type { DocMeta } from './docs.ts';

/** 썸네일 긴 변(px). 짧은 쪽은 비율대로. 원본보다 키우지 않는다. */
export const THUMB_LONG = 240;
/** JPEG 품질. */
export const THUMB_QUALITY = 0.7;
export const THUMB_MIME = 'image/jpeg';
/** Rust save_thumb 상한(200KB). 넘으면 품질을 낮춰 한 번 더 시도한다. */
const THUMB_MAX_BYTES = 200 * 1024;

export type ThumbSource = HTMLCanvasElement | ImageBitmap | HTMLImageElement;
/** 첫 쪽 그림을 주는 함수. 아직 안 그려졌으면 null. 비동기(Office DOM 굳히기)도 된다. */
export type CanvasGetter = () => ThumbSource | null | Promise<ThumbSource | null>;

/** 한가할 때 먼저 미룬 렌더: 화면에 문서를 펴고 있을 때 백필이 Office 엔진을 건드리지 않게 한다. */
export class ThumbDeferred extends Error {
  constructor() { super('thumb deferred'); }
}

export type ThumbDeps = {
  saveThumb(id: string, jpeg: Uint8Array): Promise<void>;
  readThumb(id: string): Promise<Uint8Array | null>;
  readDoc(id: string): Promise<Uint8Array>;
  /** 첫 쪽을 그린다. 못 그리면(암호 PDF·지원하지 않는 형식 등) null. 바쁘면 ThumbDeferred. */
  renderPage(meta: DocMeta, bytes: Uint8Array): Promise<ThumbSource | null>;
  objectUrl(jpeg: Uint8Array): string;
  revokeUrl(url: string): void;
  /** 한가할 때 cb를 부르고, 돌려준 함수로 취소한다. */
  scheduleIdle(cb: () => void): () => void;
  now(): number;
  currentMeta: () => DocMeta | null;
  createCanvas(w: number, h: number): HTMLCanvasElement;
  encodeCanvas(c: HTMLCanvasElement, quality: number): Promise<Uint8Array | null>;
};

/** 긴 변이 long을 넘지 않게 줄인 크기. 비율 유지, 키우지 않음. 잘못된 입력은 0×0. */
export function thumbFit(w: number, h: number, long = THUMB_LONG): { width: number; height: number } {
  if (!(w > 0) || !(h > 0) || !isFinite(w) || !isFinite(h)) return { width: 0, height: 0 };
  const s = Math.min(1, long / Math.max(w, h));
  return { width: Math.max(1, Math.round(w * s)), height: Math.max(1, Math.round(h * s)) };
}

const srcSize = (s: ThumbSource): { w: number; h: number } => {
  const w = (s as HTMLImageElement).naturalWidth ?? (s as { width: number }).width ?? 0;
  const h = (s as HTMLImageElement).naturalHeight ?? (s as { height: number }).height ?? 0;
  return { w, h };
};

export type ThumbApi = {
  thumbUrl(meta: DocMeta): Promise<string | null>;
  startThumbBackfill(metas: DocMeta[]): void;
  stopThumbBackfill(): void;
  onThumbReady(cb: (id: string, stamp: number) => void): () => void;
  makeThumbFromCanvas(id: string, source: ThumbSource): Promise<void>;
  renderFirstPageThumb(meta: DocMeta): Promise<boolean>;
  thumbAfterFirstPage(getCanvas: CanvasGetter): void;
  thumbAfterSave(getCanvas: CanvasGetter): void;
};

export function createThumbs(deps: ThumbDeps): ThumbApi {
  const listeners = new Set<(id: string, stamp: number) => void>();
  const urlCache = new Map<string, { key: string; url: string }>();
  const fire = (id: string, stamp: number) => { for (const cb of [...listeners]) { try { cb(id, stamp); } catch { /* 한 리스너 실패가 번지지 않게 */ } } };

  /** 저장하고 onThumbReady를 알린다. 저장하지 못하면 false. */
  const capture = async (id: string, source: ThumbSource): Promise<boolean> => {
    const { w, h } = srcSize(source);
    const fit = thumbFit(w, h);
    if (fit.width <= 0 || fit.height <= 0) return false;
    let canvas: HTMLCanvasElement;
    try {
      canvas = deps.createCanvas(fit.width, fit.height);
      const ctx = canvas.getContext('2d');
      if (!ctx) return false;
      ctx.fillStyle = '#ffffff'; // JPEG에 알파가 없어 투명한 바탕은 흰색으로
      ctx.fillRect(0, 0, fit.width, fit.height);
      ctx.drawImage(source, 0, 0, fit.width, fit.height);
    } catch { return false; }
    let jpeg = await deps.encodeCanvas(canvas, THUMB_QUALITY).catch(() => null);
    if (jpeg && jpeg.length > THUMB_MAX_BYTES) jpeg = await deps.encodeCanvas(canvas, 0.4).catch(() => null);
    if (!jpeg || jpeg.length === 0 || jpeg.length > THUMB_MAX_BYTES) return false;
    try { await deps.saveThumb(id, jpeg); } catch { return false; }
    fire(id, deps.now()); // stamp: 받는 쪽이 메타 thumb을 갱신해 thumbUrl 캐시 키를 바꾼다
    return true;
  };

  const onThumbReady = (cb: (id: string, stamp: number) => void): (() => void) => {
    listeners.add(cb);
    return () => { listeners.delete(cb); };
  };

  const thumbUrl = async (meta: DocMeta): Promise<string | null> => {
    if (!meta.thumb) return null;
    const key = `${meta.id}:${meta.thumb}`;
    const hit = urlCache.get(meta.id);
    if (hit && hit.key === key) return hit.url;
    const bytes = await deps.readThumb(meta.id).catch(() => null);
    if (!bytes || bytes.length === 0) return null;
    const url = deps.objectUrl(bytes);
    if (hit && hit.url !== url) { try { deps.revokeUrl(hit.url); } catch { /* 거두기 실패는 무시 */ } }
    urlCache.set(meta.id, { key, url });
    return url;
  };

  const renderFirstPageThumb = async (meta: DocMeta): Promise<boolean> => {
    let bytes: Uint8Array;
    try { bytes = await deps.readDoc(meta.id); } catch { return false; }
    let src: ThumbSource | null;
    try { src = await deps.renderPage(meta, bytes); } catch (e) { if (e instanceof ThumbDeferred) throw e; return false; }
    if (!src) return false;
    try { return await capture(meta.id, src); } catch { return false; }
  };

  // ── 백필: 썸네일 없는 문서를 한가할 때 하나씩 ──
  let running = false;
  let pumping = false;
  let queue: DocMeta[] = [];
  const failed = new Set<string>(); // 이번 세션에 실패한 id는 다시 시도하지 않음
  let cancelIdle: (() => void) | null = null;
  let idleRes: (() => void) | null = null;
  const eligible = (m: DocMeta) => !m.thumb && !failed.has(m.id);

  const pump = async (): Promise<void> => {
    if (pumping) return;
    pumping = true;
    try {
      for (;;) {
        if (!running) break;
        await new Promise<void>((res) => {
          idleRes = res;
          cancelIdle = deps.scheduleIdle(() => { cancelIdle = null; idleRes = null; res(); });
        });
        if (!running) break;
        const next = queue.find(eligible); // 한가해진 뒤에 고른다: 도중 바뀐 목록이 바로 반영된다
        if (!next) break;
        try {
          const ok = await renderFirstPageThumb(next);
          if (!running) break;
          if (ok) next.thumb = deps.now(); // 같은 실행에서 다시 그리지 않게 표시
          else failed.add(next.id);
        } catch (e) {
          if (e instanceof ThumbDeferred) queue = queue.filter((m) => m.id !== next.id); // 다음 start에서 다시
          else failed.add(next.id);
        }
      }
    } finally {
      pumping = false;
      cancelIdle = null;
      idleRes = null;
      running = false; // 다 했거나 멈췄으면 끝. 목록이 바뀌면 start가 다시 켠다.
    }
  };

  const startThumbBackfill = (metas: DocMeta[]): void => {
    queue = metas.slice();
    if (running) return; // 돌고 있으면 목록만 바꾼다
    running = true;
    void pump();
  };

  const stopThumbBackfill = (): void => {
    running = false;
    cancelIdle?.();
    cancelIdle = null;
    const r = idleRes;
    idleRes = null;
    r?.(); // 한가함을 기다리던 펌프를 깨워 끝낸다
  };

  // ── 뷰어 후크 ──
  /** 첫 쪽을 그린 뒤 한가할 때 저장. thumb이 modified_at보다 새면(바뀐 적 없음) 건너뛴다. */
  const thumbAfterFirstPage = (getCanvas: CanvasGetter): void => {
    const meta = deps.currentMeta();
    if (!meta) return;
    if (meta.thumb && meta.thumb >= meta.modified_at) return;
    const id = meta.id;
    deps.scheduleIdle(() => {
      if (deps.currentMeta()?.id !== id) return;
      void (async () => {
        let src: ThumbSource | null;
        try { src = await getCanvas(); } catch { return; }
        if (!src) return;
        const saved = await capture(id, src).catch(() => false);
        if (saved) meta.thumb = deps.now();
      })();
    });
  };

  /** 내용을 저장한 뒤에는 조건 없이 다시 만든다. */
  const thumbAfterSave = (getCanvas: CanvasGetter): void => {
    const meta = deps.currentMeta();
    if (!meta) return;
    const id = meta.id;
    deps.scheduleIdle(() => {
      if (deps.currentMeta()?.id !== id) return;
      void (async () => {
        let src: ThumbSource | null;
        try { src = await getCanvas(); } catch { return; }
        if (!src) return;
        const saved = await capture(id, src).catch(() => false);
        if (saved) meta.thumb = deps.now();
      })();
    });
  };

  return {
    thumbUrl,
    startThumbBackfill,
    stopThumbBackfill,
    onThumbReady,
    makeThumbFromCanvas: async (id: string, source: ThumbSource): Promise<void> => { await capture(id, source); },
    renderFirstPageThumb,
    thumbAfterFirstPage,
    thumbAfterSave,
  };
}

// ── 실제 의존성(앱에서만; 테스트는 createThumbs에 가짜를 넣는다) ──

const fromBase64 = (b64: string): Uint8Array => {
  const s = atob(b64);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
};

function realDeps(): ThumbDeps {
  const docs = () => import('./docs.ts');
  return {
    saveThumb: (id, jpeg) => docs().then((m) => m.saveThumb(id, jpeg)),
    readThumb: (id) => docs().then((m) => m.readThumb(id)),
    readDoc: async (id) => {
      const buf = (await docs().then((m) => m.readDoc(id))) as ArrayBuffer;
      return new Uint8Array(buf);
    },
    renderPage: renderPageReal,
    objectUrl: (jpeg) => URL.createObjectURL(new Blob([jpeg as BlobPart], { type: THUMB_MIME })),
    revokeUrl: (url) => URL.revokeObjectURL(url),
    scheduleIdle: (cb) => {
      const w = window as unknown as {
        requestIdleCallback?: (f: () => void, o?: { timeout: number }) => number;
        cancelIdleCallback?: (h: number) => void;
      };
      if (w.requestIdleCallback) {
        const h = w.requestIdleCallback(cb, { timeout: 2000 });
        return () => w.cancelIdleCallback?.(h);
      }
      const t = setTimeout(cb, 0);
      return () => clearTimeout(t);
    },
    now: () => Date.now(),
    currentMeta: () => boundCurrent?.() ?? null,
    createCanvas: (w, h) => {
      const c = document.createElement('canvas');
      c.width = w;
      c.height = h;
      return c;
    },
    encodeCanvas: (c, quality) =>
      new Promise<Uint8Array | null>((res) => {
        try {
          c.toBlob(async (b) => {
            if (!b) { res(null); return; }
            try { res(new Uint8Array(await b.arrayBuffer())); } catch { res(null); }
          }, THUMB_MIME, quality);
        } catch { res(null); }
      }),
  };
}

/** 실제 첫 쪽 렌더. 뷰어가 쓰는 같은 엔진을 쓴다. 못 그리면 null, 바쁘면 ThumbDeferred. */
async function renderPageReal(meta: DocMeta, bytes: Uint8Array): Promise<ThumbSource | null> {
  const { kindOf, sniffKind } = await import('./docs.ts');
  const ext = kindOf(meta.name);
  const kind = ext === '?' ? (sniffKind(bytes) ?? '?') : ext;
  if (kind === 'HWP' || kind === 'HWPX') return renderHwp(bytes);
  if (kind === 'PDF') return renderPdf(bytes);
  if (kind === 'DOCX' || kind === 'XLSX' || kind === 'PPTX' || kind === 'DOC' || kind === 'XLS' || kind === 'PPT') {
    return renderOffice(kind, bytes);
  }
  return renderBitmap(bytes); // 이미지·스캔 바이트(뷰어가 못 여는 형식도 백필은 만든다)
}

type HwpForThumb = {
  pageCount(): number;
  getPageInfo(i: number): string;
  renderPageToCanvas(i: number, c: HTMLCanvasElement, s: number): void;
  free(): void;
};

// rhwp wasm 초기화(main.ts boot). 기다리지 않으면 앱을 켠 직후 뒷채우기가 HwpDocument를 못 만들고 그 문서를 실패로 친다.
let hwpReady: Promise<unknown> = Promise.resolve();
export const bindHwpReady = (p: Promise<unknown>): void => { hwpReady = p; };

async function renderHwp(bytes: Uint8Array): Promise<ThumbSource | null> {
  let d: HwpForThumb | null = null;
  try {
    await hwpReady;
    const { HwpDocument } = await import('@rhwp/core');
    d = new HwpDocument(bytes) as unknown as HwpForThumb;
    if (d.pageCount() < 1) return null;
    const info = JSON.parse(d.getPageInfo(0)) as { width: number; height: number };
    const long = Math.max(info.width, info.height);
    if (!(long > 0)) return null;
    const c = document.createElement('canvas');
    d.renderPageToCanvas(0, c, 480 / long); // 절반 크기로 그려 capture에서 240으로 줄인다
    return c;
  } catch { return null; } finally { try { d?.free(); } catch { /* 해제 실패 무시 */ } }
}

async function renderPdf(bytes: Uint8Array): Promise<ThumbSource | null> {
  const { getDocument } = await import('pdfjs-dist/legacy/build/pdf.mjs');
  const task = getDocument({ data: bytes.slice() });
  try {
    const pdf = await task.promise; // 암호 PDF는 PasswordException → null(아이콘)
    if (pdf.numPages < 1) return null;
    const page = await pdf.getPage(1);
    const viewport = page.getViewport({ scale: 2 });
    const c = document.createElement('canvas');
    c.width = Math.max(1, Math.floor(viewport.width));
    c.height = Math.max(1, Math.floor(viewport.height));
    await page.render({ canvas: c, viewport }).promise;
    return c;
  } catch { return null; } finally { await task.destroy().catch(() => { /* 이미 닫힘 */ }); }
}

async function renderOffice(kind: 'DOCX' | 'XLSX' | 'PPTX' | 'DOC' | 'XLS' | 'PPT', bytes: Uint8Array): Promise<ThumbSource | null> {
  const office = await import('./office.ts');
  if (office.officeIsOpen()) throw new ThumbDeferred(); // 펴 놓은 문서의 zoom·DOM을 건드리지 않는다
  // 문자열 경로 import()는 번들에 안 들어가 빌드에서 404가 난다 — office.ts의 glob 로더를 쓴다
  const loading = office.loadOfficeModule(kind);
  if (!loading) return null;
  const box = document.createElement('div');
  box.setAttribute('aria-hidden', 'true');
  box.style.cssText = 'position:fixed;left:-10000px;top:0;visibility:hidden;pointer-events:none;';
  document.body.appendChild(box);
  try {
    const mod = await loading;
    const ui = { loadStep: async () => {}, toast: () => {}, cssScale: () => 1 };
    const doc = await mod.open(box, bytes, ui as unknown as Parameters<typeof mod.open>[2]);
    try {
      const page = box.querySelector<HTMLElement>('.page');
      if (!page) return null;
      return await elementToThumbSource(page);
    } finally { try { doc.close(); } catch { /* 닫기 실패 무시 */ } }
  } catch (e) { if (e instanceof ThumbDeferred) throw e; return null; } finally { box.remove(); }
}

async function renderBitmap(bytes: Uint8Array): Promise<ThumbSource | null> {
  try {
    const blob = new Blob([bytes as BlobPart]);
    if (typeof createImageBitmap !== 'function') return null;
    const bmp = await createImageBitmap(blob);
    if (!bmp.width || !bmp.height) { bmp.close(); return null; }
    return bmp;
  } catch { return null; }
}

/** DOM 쪽을 그림으로 굳힌다(뷰어 출력 재사용. 글자 위주라 240px에는 충분). */
export async function elementToThumbSource(el: HTMLElement): Promise<HTMLCanvasElement | null> {
  try {
    const w = el.offsetWidth || el.scrollWidth;
    const h = el.offsetHeight || el.scrollHeight;
    if (!(w > 0) || !(h > 0)) return null;
    const clone = el.cloneNode(true) as HTMLElement;
    inlineStyles(el, clone);
    clone.setAttribute('xmlns', 'http://www.w3.org/1999/xhtml');
    const svg =
      `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}">` +
      `<foreignObject width="100%" height="100%">${new XMLSerializer().serializeToString(clone)}</foreignObject></svg>`;
    if (svg.length > 2_000_000) return null; // 너무 큰 쪽은 아이콘으로
    const img = new Image();
    await new Promise<void>((res, rej) => {
      img.onload = () => res();
      img.onerror = () => rej(new Error('thumb raster failed'));
      img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
    });
    const c = document.createElement('canvas');
    c.width = w;
    c.height = h;
    const ctx = c.getContext('2d');
    if (!ctx) return null;
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, w, h);
    ctx.drawImage(img, 0, 0, w, h);
    return c;
  } catch { return null; }
}

/** 복제본에 계산된 글자·색 스타일을 그대로 적어 foreignObject에서도 비슷하게 보이게 한다. */
function inlineStyles(src: Element, dst: Element): void {
  const sWalker = document.createTreeWalker(src, NodeFilter.SHOW_ELEMENT);
  const dWalker = document.createTreeWalker(dst, NodeFilter.SHOW_ELEMENT);
  const pairs: [Element, Element][] = [[src, dst]];
  for (;;) {
    const s = sWalker.nextNode() as Element | null;
    const d = dWalker.nextNode() as Element | null;
    if (!s || !d) break;
    pairs.push([s, d]);
  }
  for (const [s, d] of pairs) {
    if (s instanceof HTMLCanvasElement && d instanceof HTMLCanvasElement) {
      d.width = s.width; d.height = s.height;
      d.getContext('2d')?.drawImage(s, 0, 0);
      continue;
    }
    const cs = getComputedStyle(s);
    (d as HTMLElement).style.cssText = cs.cssText;
    if (s instanceof HTMLImageElement && d instanceof HTMLImageElement) {
      d.src = s.src; d.width = s.naturalWidth || s.width; d.height = s.naturalHeight || s.height;
    }
  }
}

// ── 모듈 단일체(앱 실행). 테스트는 createThumbs를 직접 쓴다. ──
let boundCurrent: (() => DocMeta | null) | null = null;
/** main.ts가 한 번 부른다: 지금 열린 문서. */
export const bindThumbCurrent = (p: () => DocMeta | null): void => { boundCurrent = p; };

let inst: ThumbApi | null = null;
const api = (): ThumbApi => (inst ??= createThumbs(realDeps()));

export const thumbUrl = (meta: DocMeta): Promise<string | null> => api().thumbUrl(meta);
export const startThumbBackfill = (metas: DocMeta[]): void => api().startThumbBackfill(metas);
export const stopThumbBackfill = (): void => api().stopThumbBackfill();
export const onThumbReady = (cb: (id: string, stamp: number) => void): (() => void) => api().onThumbReady(cb);
export const makeThumbFromCanvas = (id: string, source: ThumbSource): Promise<void> =>
  api().makeThumbFromCanvas(id, source);
export const renderFirstPageThumb = (meta: DocMeta): Promise<boolean> => api().renderFirstPageThumb(meta);
export const thumbAfterFirstPage = (getCanvas: CanvasGetter): void => api().thumbAfterFirstPage(getCanvas);
export const thumbAfterSave = (getCanvas: CanvasGetter): void => api().thumbAfterSave(getCanvas);
