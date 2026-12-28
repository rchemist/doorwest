// PDF 보기(읽기 전용): PDF.js로 열어 HWP 화면과 같은 규칙으로 쪽을 만든다.
// 화면에 가까운 쪽만 그리고 멀어지면 비트맵을 비워 메모리를 아낀다(drawPage/dropPage는 main.ts와 같은 모양).
// 양식 칸 채우기·서명은 pdf-edit.ts가 이 모듈의 쪽 상태(pdfState)를 빌려 얹는다. 한국어 주석, 화면 문구는 조용한 종이 톤을 따른다.
import { getDocument, GlobalWorkerOptions } from 'pdfjs-dist/legacy/build/pdf.mjs';
import type { PDFDocumentLoadingTask, PDFDocumentProxy } from 'pdfjs-dist';
import pdfWorkerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import { invoke } from '@tauri-apps/api/core';
import { t } from './i18n';
import { thumbAfterFirstPage } from './thumbs.ts';
import { backingScale, getScale, resetZoom, setSurface } from './zoom';

// 워커는 Vite가 에셋으로 내보낸 주소를 쓴다(빌드물 안에서 같은 출처로 서브된다).
GlobalWorkerOptions.workerSrc = pdfWorkerUrl;

const pagesEl = document.getElementById('pages') as HTMLElement;
const statusEl = document.getElementById('doc-status') as HTMLElement;

// main.ts의 진행 카드·토스트를 그대로 쓴다. 열기 경로에서 넘겨 받는다(모듈 순환을 피하려고).
export type PdfUi = {
  showLoading(name: string, size?: number): void;
  loadStep(n: number, barTo: number, barMs: number, pages?: number): Promise<void>;
  toast(msg: string): void;
  /** 암호가 걸린 PDF의 암호를 묻는다. 취소하면 null. wrong은 앞서 넣은 암호가 틀렸을 때 true. */
  askPassword(name: string, wrong: boolean): Promise<string | null>;
  /** 암호 묻기를 취소하면 잠긴 자리표시 대신 홈으로 돌아간다(체크리스트 I8). */
  cancelToHome(): void;
};

// w·h는 배율 1의 쪽 크기(pt). 확대·축소(zoom.ts)가 쪽 상자를 다시 잴 때 쓴다.
type PdfView = { el: HTMLDivElement; canvas: HTMLCanvasElement | null; drawn: boolean; seq: number; w: number; h: number };

let pdf: PDFDocumentProxy | null = null;
let task: PDFDocumentLoadingTask | null = null; // destroy()는 v6부터 문서가 아니라 읽기 작업에 있다.
let views: PdfView[] = [];
let observer: IntersectionObserver | null = null;
let srcPassword: string | undefined; // 암호로 연 문서면 다시 열 때(reloadPdf) 같은 암호를 쓴다.
/** 암호로 연 PDF면 그 암호. 저장할 때 풀었다가 같은 암호로 다시 잠근다(pdf-lock.ts). */
export const pdfPassword = () => srcPassword;
let srcBytes: Uint8Array | null = null; // 저장(pdf-lib)에 쓸 원본 바이트. PDF.js에 넘긴 버퍼와 따로 둔다.

// 고치기 모듈(pdf-edit.ts)이 쓰는 현재 문서 상태. 열린 PDF가 없으면 null.
export function pdfState() {
  if (!pdf || !srcBytes) return null;
  return { pdf, bytes: srcBytes, scale: getScale(), pageEls: views.map((v) => v.el) };
}

// 문서를 내려 놓을 때(다른 문서 열기·다시 읽기) 고치기 상태를 거두게 하는 고리. 순환 import를 피한다.
export const pdfHooks = { onClose: () => {} };

export function setPdfStatus(state: string) {
  if (pdf) statusEl.textContent = `${srcPassword !== undefined ? `${t("암호 문서")} · ` : ''}${state} · PDF · ${t("{n}쪽", { n: pdf.numPages })}`;
}

// 측정 표시는 main.ts와 같은 logcat 태그(S0)로 남겨 기기 측정을 이어 받는다.
const mark = (label: string) => {
  const ms = Math.round(performance.now());
  console.log(`S0 ${label} js+${ms}ms`);
  invoke('mark', { label }).catch(() => {});
};

const fmtSize = (n: number) => (n >= 1 << 20 ? `${(n / (1 << 20)).toFixed(1)}MB` : `${Math.max(1, Math.round(n / 1024))}KB`);

async function drawPage(i: number) {
  const v = views[i];
  if (!pdf || v.drawn) return;
  v.drawn = true;
  const seq = ++v.seq; // 그리는 동안 쪽이 화면 밖으로 나갔는지 판별하는 표식.
  try {
    const page = await pdf.getPage(i + 1);
    if (!v.drawn || seq !== v.seq) return; // 기다리는 동안 화면 밖으로 나갔다.
    // 새 캔버스에 다 그린 뒤 바꿔 끼운다. 확대 후 다시 그리는 동안 옛 그림(CSS로 늘어남)이 보이게.
    const canvas = document.createElement('canvas');
    const viewport = page.getViewport({ scale: backingScale(v.w, v.h) });
    canvas.width = Math.max(1, Math.floor(viewport.width));
    canvas.height = Math.max(1, Math.floor(viewport.height));
    await page.render({ canvas, viewport }).promise;
    if (seq !== v.seq) { canvas.width = 0; canvas.height = 0; return; } // 더 새 그리기가 시작됐다.
    if (v.canvas) {
      v.el.replaceChild(canvas, v.canvas);
      v.canvas.width = 0; // 옛 비트맵 메모리를 돌려준다.
      v.canvas.height = 0;
    } else {
      v.el.prepend(canvas); // 덮개(칸·서명)보다 앞에 둔다.
    }
    v.canvas = canvas;
  } catch {
    if (seq === v.seq) v.drawn = false; // 다시 화면에 들어오면 다시 시도한다.
    return;
  }
  if (seq === v.seq && !v.drawn) dropPage(i); // 그리는 동안 멀어졌으면 비트맵을 돌려준다.
}

function dropPage(i: number) {
  const v = views[i];
  if (!v.canvas) return;
  v.canvas.width = 0; // 화면 밖 쪽의 비트맵 메모리를 돌려준다.
  v.canvas.height = 0;
  v.drawn = false;
}

// HWP와 같은 폭 규칙: Math.min(#pages 폭, 900) - 32 (CSS px).
async function layout() {
  if (!pdf) return;
  observer?.disconnect();
  pagesEl.replaceChildren();
  views = [];
  // 쪽 크기를 모두 읽어 스크롤 길이를 처음부터 정확히 만든다(HWP의 getPageInfo 전체 읽기와 같은 자리).
  const pages = await Promise.all(Array.from({ length: pdf.numPages }, (_, i) => pdf!.getPage(i + 1)));
  if (pages.length === 0) { statusEl.textContent = t("빈 문서"); return; }
  const first = pages[0].getViewport({ scale: 1 });
  setSurface(pdfSurface, first.width); // 폭 맞춤 × 확대 배수(zoom.ts)
  const cssScale = getScale();
  pages.forEach((page, i) => {
    const vp = page.getViewport({ scale: 1 });
    const el = document.createElement('div');
    el.className = 'page';
    el.dataset.page = String(i);
    el.style.width = `${vp.width * cssScale}px`;
    el.style.height = `${vp.height * cssScale}px`;
    pagesEl.appendChild(el);
    views.push({ el, canvas: null, drawn: false, seq: 0, w: vp.width, h: vp.height });
  });
  observer = new IntersectionObserver((entries) => {
    for (const e of entries) {
      const i = Number((e.target as HTMLElement).dataset.page);
      if (e.isIntersecting) void drawPage(i); else dropPage(i);
    }
  }, { root: pagesEl, rootMargin: '100% 0px' });
  views.forEach((v) => observer!.observe(v.el));
}

// 확대·축소(zoom.ts)가 쪽 크기를 바꾸고 다시 그릴 때 쓰는 연결점.
const pdfSurface = {
  count: () => views.length,
  el: (i: number) => views[i].el,
  size: (i: number): [number, number] => [views[i].w, views[i].h],
  drawn: (i: number) => views[i].drawn,
  redraw: (i: number) => { views[i].drawn = false; void drawPage(i); },
  drop: dropPage,
};

/** 첫 쪽 캔버스(썸네일용). 아직 안 그려졌으면 null. */
export const pdfFirstCanvas = (): HTMLCanvasElement | null => views[0]?.canvas ?? null;

// 이전 문서를 내려 놓는다. HWP를 다시 열 때도 main.ts에서 부른다.
export function closePdf() {
  pdfHooks.onClose();
  srcBytes = null;
  srcPassword = undefined;
  const done = task?.destroy() ?? null;
  task = null;
  pdf = null;
  observer?.disconnect();
  observer = null;
  views = [];
  done?.catch(() => { /* 이미 닫힌 문서 */ });
}

export async function openPdf(name: string, bytes: Uint8Array, ui: PdfUi) {
  closePdf();
  resetZoom(); // 새 문서는 폭 맞춤부터
  if (!document.getElementById('load-bar')) ui.showLoading(name, bytes.length);
  const sizeEl = document.querySelector('.lc-size');
  if (sizeEl) sizeEl.textContent = fmtSize(bytes.length);
  await ui.loadStep(1, 0.25, 600);
  const kb = Math.max(1, bytes.length / 1024);
  await ui.loadStep(2, 0.72, Math.min(10000, 700 + kb * 1.6) * 1.15);
  const t0 = performance.now();
  // PDF.js는 data를 워커로 넘기며 원본 버퍼를 못 쓰게 할 수 있으니, 저장용 바이트는 따로 보관한다.
  // 암호가 걸린 문서는 암호를 물어 다시 연다. 틀리면 다시 묻고, 취소하면 그만둔다.
  let password: string | undefined;
  for (;;) {
    try {
      task = getDocument({ data: bytes.slice(), password });
      pdf = await task.promise;
      srcBytes = bytes;
      srcPassword = password;
      break;
    } catch (e) {
      const err = e as { name?: string; code?: number } | null;
      void task?.destroy().catch(() => { /* 실패한 읽기 작업을 거둔다 */ });
      task = null;
      if (err?.name === 'PasswordException') {
        const next = await ui.askPassword(name, password !== undefined);
        if (next !== null) { password = next; continue; }
        ui.cancelToHome();
        return;
      }
      statusEl.textContent = t("열 수 없는 문서");
      pagesEl.replaceChildren();
      ui.toast(t("이 문서는 열 수 없어요"));
      console.error('S0 pdf open failed', e);
      return;
    }
  }
  const t1 = performance.now();
  mark('pdf_parsed');
  await ui.loadStep(3, 0.96, 900, pdf.numPages);
  await layout();
  mark('pdf_laid_out');
  await drawPage(0);
  void thumbAfterFirstPage(pdfFirstCanvas); // 썸네일: 한가할 때 첫 쪽을 저장
  const t2 = performance.now();
  setPdfStatus(t("읽기 전용"));
  document.getElementById('capsule')!.hidden = false;
  mark('pdf_first_page');
  console.log(`S0 pdf parse=${Math.round(t1 - t0)}ms layout+page0=${Math.round(t2 - t1)}ms pages=${pdf.numPages} bytes=${bytes.length}`);
}

// 저장한 바이트로 조용히 다시 연다(진행 카드 없이). 확대 배수는 그대로, 스크롤 위치는 비율로 지킨다.
// 다시 그린 쪽은 파일에 실제로 들어간 값·서명이라, 저장 결과를 그대로 보여 준다.
export async function reloadPdf(bytes: Uint8Array) {
  const ratio = pagesEl.scrollHeight ? pagesEl.scrollTop / pagesEl.scrollHeight : 0;
  const left = pagesEl.scrollLeft; // 확대 배수는 그대로 두므로 가로 자리도 그대로다.
  const password = srcPassword;
  // 새 문서가 열리는 것을 확인한 뒤에 옛 문서를 내려 놓는다(열기에 실패해도 화면이 비지 않게).
  const next = getDocument({ data: bytes.slice(), password });
  let nextPdf: PDFDocumentProxy;
  try { nextPdf = await next.promise; } catch (e) { void next.destroy().catch(() => {}); throw e; }
  closePdf();
  srcPassword = password;
  task = next;
  pdf = nextPdf;
  srcBytes = bytes;
  await layout();
  pagesEl.scrollTop = ratio * pagesEl.scrollHeight;
  pagesEl.scrollLeft = left;
  setPdfStatus(t("읽기 전용"));
  void thumbAfterFirstPage(pdfFirstCanvas); // 저장 뒤 다시 그린 첫 쪽으로 썸네일도 다시 만든다
}
