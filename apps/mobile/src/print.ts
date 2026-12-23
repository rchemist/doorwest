// 인쇄: OS 인쇄 화면(프린터로 보내기·PDF로 저장)을 띄운다.
// Android: MainActivity.onWebViewCreate가 "DoorWestPrint"로 붙인 다리(PrintBridge.kt).
// iOS: Rust 명령 print_doc이 UIPrintInteractionController를 띄운다(src-tauri/src/ios.rs).
// - PDF 문서: 작업 사본 파일을 그대로 넘긴다.
// - HWP·HWPX: 쪽마다 벡터 SVG를 담은 인쇄 전용 DOM(#print-root)을 만들고 웹뷰를 인쇄한다.
//   Android는 인쇄 화면이 끝나면, iOS는 그 DOM을 쪽 크기 PDF로 만든 직후 네이티브 쪽이
//   window.__dwPrintDone()을 불러 #print-root를 거둔다.
// - 진행 카드(progress.ts): 쪽 그리기 "인쇄 준비 중 N/M쪽" → iOS는 이어서 "PDF 만드는 중 N/M쪽"
//   (네이티브가 print-progress 이벤트로 알린다). 어느 단계에서든 그만두기로 멈춘다.
// 데스크톱·개발 브라우저에는 둘 다 없으므로 window.print()로 대신하고 afterprint에 거둔다.

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { HwpDocument } from '@rhwp/core';
import { t } from './i18n';
import { startProgress, type Progress } from './progress';

type DoorWestPrint = {
  printPdf(path: string, title: string): boolean;
  printWebView(title: string): boolean;
  // PDF로 보내기: 인쇄 화면 없이 #print-root를 files/out/<title>.pdf로 쓴다. 끝나면 window.__dwPdfSaved(경로|null).
  savePdf?(title: string, wPx: number, hPx: number): boolean;
  cancelPdf?(): void;
  // 다음 savePdf 동안 그만두기 단추 자리(CSS px). PDF를 쓰는 동안 웹 화면이 누름을 받지 못하므로
  // 네이티브가 그 자리에 투명한 단추를 겹쳐 대신 받는다(iOS printNative와 같은 길).
  setPdfCancelRect?(x: number, y: number, w: number, h: number, note: string): void;
};

/** print: OS 인쇄 화면. pdf: 쪽 크기 PDF 파일을 만들어 OS 공유 화면으로 보낸다(PDF로 보내기). */
export type OutMode = 'print' | 'pdf';

/**
 * 사본 붙이기: PDF로 보내기에서 PDF 파일이 만들어지면 공유 시트 대신 이 함수에 경로를 넘긴다.
 * 돌려주는 경로(쪽을 덧붙인 PDF)를 공유 시트로 보낸다. null이면 실패로 본다.
 */
export type PdfPost = (pdfPath: string) => Promise<string | null>;
let pdfPost: PdfPost | null = null;
/** run 동안 mode 'pdf' 출력에 post를 건다. 끝나면 거둔다. */
export async function withPdfPost<T>(post: PdfPost | null, run: () => Promise<T>): Promise<T> {
  pdfPost = post;
  try { return await run(); } finally { pdfPost = null; }
}
// 만들기만 하기: AI에게 넘기기 "파일로"와 같이 만든 PDF를 공유하지 않고 JS로 받아 갈 때 쓴다.
// 만든 경로는 pdfPost가 이미 받았으므로 여기서는 공유만 건너뛴다.
let buildOnly = false;
export async function withPdfBuild<T>(run: () => Promise<T>): Promise<T> {
  buildOnly = true;
  try { return await run(); } finally { buildOnly = false; }
}
async function postAndShare(path: string, name: string, anchor: DOMRect | undefined): Promise<boolean> {
  const out = pdfPost ? await pdfPost(path) : path;
  if (!out) throw new Error(t("PDF를 만들지 못했어요"));
  if (buildOnly) return true; // 공유하지 않는다 — 만든 경로는 pdfPost가 이미 받았다
  const { shareFile } = await import('./share');
  return shareFile(out, `${jobTitle(name)}.pdf`, anchor);
}

const bridge = () => (window as unknown as { DoorWestPrint?: DoorWestPrint }).DoorWestPrint;
const jobTitle = (name: string) => name.replace(/\.[^.]+$/, '') || t("문서");
// rhwp 쪽 크기는 96dpi 기준 px다. 인쇄는 실제 길이(mm)로 맞춘다.
const mm = (px: number) => `${((px * 25.4) / 96).toFixed(2)}mm`;

// iOS 인쇄 명령. path가 없으면 #print-root를 page(쪽 크기, px) 크기의 PDF로 만들어 인쇄한다.
// 명령이 없는 환경(데스크톱·Android)이면 false. anchor는 iPad 인쇄 말풍선을 붙일 자리(공유 단추)다.
// cancel은 진행 카드의 그만두기 단추 자리다. PDF를 만드는 동안 WebKit이 웹 페이지에 누름을 넘기지 않으므로
// 네이티브 쪽이 그 자리에 투명한 단추를 겹쳐 대신 받는다.
async function printNative(path: string | null, name: string, anchor?: DOMRect, page?: [number, number], cancel?: DOMRect | null, share = false, hold = false): Promise<boolean> {
  const box = (r?: DOMRect | null) => (r ? [r.x, r.y, r.width, r.height] : null);
  try {
    return (await invoke<boolean>('print_doc', { path, title: jobTitle(name), anchor: box(anchor), page: page ?? null, cancel: box(cancel), share, hold })) === true;
  } catch {
    return false;
  }
}

/** PDF 작업 사본(files/out/<이름>)을 그대로 인쇄한다. 인쇄할 길이 없으면 false. */
export async function printPdfFile(path: string, name: string, anchor?: DOMRect): Promise<boolean> {
  const b = bridge();
  if (b?.printPdf) {
    try {
      return b.printPdf(path, jobTitle(name)) === true;
    } catch {
      return false;
    }
  }
  return printNative(path, name, anchor);
}

function cleanup() {
  document.getElementById('print-root')?.remove();
  document.getElementById('print-page-style')?.remove();
  delete (window as unknown as { __dwPrintDone?: () => void }).__dwPrintDone;
}

// iOS: print_doc이 #print-root를 PDF로 조각조각 만들며 보내는 진행. finished면 끝(ok는 성공 여부).
type PrintProgress = { done: number; total: number; finished: boolean; ok: boolean; cancelled?: boolean; path?: string };

// iOS에서 #print-root를 PDF로 만드는 동안 진행 카드를 "PDF 만드는 중 N/M쪽"으로 움직인다.
// print_doc을 받아들이지 않은 환경이면 false, 받아들였으면 PDF 만들기가 끝날 때까지 기다려 true.
// 실패하면(그만두기 말고) 던진다.
async function printNativeHwp(name: string, page: [number, number], anchor: DOMRect | undefined, p: Progress, isAborted: () => boolean, share = false, hold = false): Promise<false | { path?: string }> {
  let finish: (e: PrintProgress) => void = () => {};
  const finished = new Promise<PrintProgress>((r) => { finish = r; });
  let unlisten: UnlistenFn | null = null;
  try {
    unlisten = await listen<PrintProgress>('print-progress', (ev) => {
      const e = ev.payload;
      if (e.total > 0) p.set(e.done, e.total);
      if (e.finished) finish(e);
    });
  } catch { /* Tauri 밖(개발 브라우저): 아래 invoke도 실패해 false가 된다 */ }
  try {
    p.title(t("PDF 만드는 중"));
    if (isAborted()) { cleanup(); return {}; } // 넘기기 전에 그만뒀으면 PDF를 만들지 않는다.
    const cancel = document.querySelector('.dw-progress .pp-cancel')?.getBoundingClientRect();
    if (!(await printNative(null, name, anchor, page, cancel, share, hold))) return false;
    const e = await finished;
    if (!e.ok && !e.cancelled && !isAborted()) throw new Error(t("PDF를 만들지 못했어요"));
    return { path: e.path };
  } finally {
    unlisten?.();
  }
}

// Android: #print-root를 인쇄 화면 없이 PDF 파일로 쓰고(DoorWestPrint.savePdf) OS 공유 화면으로 보낸다.
// 다리가 없으면 null(이 기기에서 못 함). 만들지 못했거나 그만두면 false.
async function savePdfAndroid(name: string, kind: string, page: [number, number], anchor: DOMRect | undefined): Promise<boolean | null> {
  const b = bridge();
  if (!b?.savePdf) return null;
  let cancelled = false;
  const p = startProgress({ title: t("PDF 만드는 중"), kind, onCancel: () => { cancelled = true; try { b.cancelPdf?.(); } catch { /* 없음 */ } } });
  const w = window as unknown as { __dwPdfSaved?: (path: string | null) => void };
  await p.ready; // 그만두기 단추가 그려진 뒤 그 자리를 잰다
  const r = document.querySelector('.dw-progress .pp-cancel')?.getBoundingClientRect();
  if (r) { try { b.setPdfCancelRect?.(r.x, r.y, r.width, r.height, t("그만두는 중이에요")); } catch { /* 옛 앱 */ } }
  try {
    const path = await new Promise<string | null>((resolve) => {
      w.__dwPdfSaved = resolve;
      let ok = false;
      try { ok = b.savePdf!(jobTitle(name), page[0], page[1]) === true; } catch { /* 아래 */ }
      if (!ok) resolve(null);
    });
    p.done();
    if (cancelled) return false; // 그만둔 뒤 다 만들어져 돌아와도 공유하지 않는다(네이티브가 파일을 지운다)
    if (!path) throw new Error(t("PDF를 만들지 못했어요"));
    return await postAndShare(path, name, anchor);
  } finally {
    p.done();
    delete w.__dwPdfSaved;
  }
}

/** HWP·HWPX를 쪽별 SVG로 그려 인쇄 화면을 띄운다. 그만두면 아무것도 남기지 않고 끝난다. */
export async function printHwp(doc: HwpDocument, name: string, anchor?: DOMRect, mode: OutMode = 'print'): Promise<boolean> {
  cleanup();
  const n = doc.pageCount();
  if (n < 1) throw new Error(t("쪽이 없어요"));
  let aborted = false;
  const kind = /\.hwpx$/i.test(name) ? 'HWPX' : 'HWP';
  const progress = startProgress({
    title: mode === 'pdf' ? t("PDF 준비 중") : t("인쇄 준비 중"),
    kind,
    total: n,
    // iOS에서 PDF를 만드는 중이면 네이티브 쪽에도 그만두라고 알린다(그 밖에서는 할 일 없음).
    onCancel: () => { aborted = true; invoke('print_cancel').catch(() => {}); },
  });
  const first = JSON.parse(doc.getPageInfo(0)) as { width: number; height: number };
  const W = mm(first.width);
  const H = mm(first.height);

  // 용지는 첫 쪽 크기로 정한다. 크기가 다른 쪽은 SVG viewBox 비율을 지켜 그 안에 맞춘다.
  const style = document.createElement('style');
  style.id = 'print-page-style';
  style.textContent = `@page { size: ${W} ${H}; margin: 0; }`;
  document.head.appendChild(style);

  const root = document.createElement('div');
  root.id = 'print-root';
  root.setAttribute('aria-hidden', 'true');
  document.body.appendChild(root);

  await progress.ready; // 첫 쪽을 그리기 전에 카드를 화면에 올려 둔다.
  const t0 = performance.now();
  let chars = 0;
  let mixed = 0;
  try {
    for (let i = 0; i < n; i++) {
      if (aborted) break;
      const info = i === 0 ? first : (JSON.parse(doc.getPageInfo(i)) as { width: number; height: number });
      if (Math.abs(info.width - first.width) > 1 || Math.abs(info.height - first.height) > 1) mixed++;
      const svg = doc.renderPageSvg(i);
      chars += svg.length;
      const page = document.createElement('div');
      page.className = 'print-page';
      page.style.width = W;
      page.style.height = H;
      page.innerHTML = svg;
      const el = page.querySelector('svg');
      // viewBox가 없으면 크기를 바꿀 때 잘리므로 쪽 크기(px)로 넣어 준다.
      if (el && !el.hasAttribute('viewBox')) el.setAttribute('viewBox', `0 0 ${info.width} ${info.height}`);
      root.appendChild(page);
      progress.set(i + 1);
      // 큰 문서에서도 화면이 멈추지 않게 몇 쪽마다 한 번 숨을 돌린다.
      if (i % 6 === 5) await new Promise((r) => setTimeout(r, 0));
    }
    // 글자를 배치해야 글꼴(부분 집합)을 내려받으므로, 배치를 강제한 뒤 글꼴이 다 올 때까지 기다린다.
    if (!aborted) {
      void root.offsetHeight;
      await document.fonts.ready;
    }
  } catch (e) {
    progress.done();
    cleanup();
    throw e;
  }
  if (aborted) {
    progress.done();
    cleanup();
    console.log(`S0 print aborted pages=${n}`);
    return true;
  }
  console.log(`S0 print pages=${n} svgChars=${chars} mixedSize=${mixed} prepMs=${Math.round(performance.now() - t0)}`);

  (window as unknown as { __dwPrintDone?: () => void }).__dwPrintDone = cleanup;
  const b = bridge();
  if (mode === 'pdf' && b?.savePdf) {
    progress.done();
    return (await savePdfAndroid(name, kind, [first.width, first.height], anchor)) !== null;
  }
  if (mode === 'print' && b?.printWebView) {
    // Android: 쪽 나누기·미리 보기는 OS 인쇄 화면이 맡고 그 화면이 스스로 진행을 보여 준다.
    progress.done();
    try {
      if (b.printWebView(jobTitle(name)) === true) return true;
    } catch { /* 아래 대체로 */ }
  }
  // iOS: WebKit은 인쇄 폭을 종이보다 넓게 잡고 줄여 그리므로 mm 고정 크기는 쪽마다 넘친다.
  // 쪽을 인쇄 폭에 맞추고 높이는 SVG 비율로 정한다(app.css "iOS 인쇄").
  root.classList.add('fit-width');
  const hold = mode === 'pdf' && pdfPost !== null;
  let native: false | { path?: string };
  try {
    native = await printNativeHwp(name, [first.width, first.height], anchor, progress, () => aborted, mode === 'pdf', hold);
  } finally {
    progress.done();
  }
  if (native) {
    if (hold && native.path) return postAndShare(native.path, name, anchor);
    return true;
  }
  root.classList.remove('fit-width');
  if (mode === 'pdf') { cleanup(); return false; } // PDF 파일을 만들 길이 없는 환경
  // 다리가 없는 환경(데스크톱·개발): 브라우저 인쇄 화면을 쓴다.
  window.addEventListener('afterprint', cleanup, { once: true });
  window.print();
  return true;
}

/**
 * Office(DOCX·XLSX·PPTX): 형식 모듈이 만든 인쇄용 쪽(.print-page)을 #print-root에 넣고 HWP와 같은 길로 인쇄한다.
 * 쪽에 data-w·data-h(배율 1 CSS px)가 있으면 용지를 그 크기로 맞추고, 없으면 A4 세로(여백 10mm)에
 * 브라우저가 나누게 한다(XLSX 표).
 */
export async function printElements(name: string, kind: string, make: () => Promise<HTMLElement[]>, anchor?: DOMRect, mode: OutMode = 'print'): Promise<boolean> {
  cleanup();
  let aborted = false;
  const progress = startProgress({ title: mode === 'pdf' ? t("PDF 준비 중") : t("인쇄 준비 중"), kind, total: 1, onCancel: () => { aborted = true; } });
  const t0 = performance.now();
  let pages: HTMLElement[];
  const root = document.createElement('div');
  root.id = 'print-root';
  root.setAttribute('aria-hidden', 'true');
  const style = document.createElement('style');
  style.id = 'print-page-style';
  try {
    pages = await make();
    if (!pages.length) throw new Error(t("쪽이 없어요"));
    const w = Number(pages[0].dataset.w);
    const h = Number(pages[0].dataset.h);
    const sized = w > 0 && h > 0;
    style.textContent = sized ? `@page { size: ${mm(w)} ${mm(h)}; margin: 0; }` : '@page { size: A4; margin: 10mm; }';
    document.head.appendChild(style);
    for (const p of pages) {
      if (sized) { p.style.width = mm(Number(p.dataset.w) || w); p.style.height = mm(Number(p.dataset.h) || h); }
      else p.classList.add('flow');
      root.appendChild(p);
    }
    document.body.appendChild(root);
    progress.set(1);
    if (!aborted) {
      void root.offsetHeight;
      await document.fonts.ready;
    }
  } catch (e) {
    progress.done();
    cleanup();
    throw e;
  }
  progress.done();
  if (aborted) { cleanup(); return true; }
  console.log(`S0 print office kind=${kind} pages=${pages.length} prepMs=${Math.round(performance.now() - t0)}`);

  (window as unknown as { __dwPrintDone?: () => void }).__dwPrintDone = cleanup;
  const b = bridge();
  const w = Number(pages[0].dataset.w) || 794; // 크기를 모르면 A4(96dpi px)
  const h = Number(pages[0].dataset.h) || 1123;
  if (mode === 'pdf' && b?.savePdf) return (await savePdfAndroid(name, kind, [w, h], anchor)) !== null;
  if (mode === 'print' && b?.printWebView) {
    try {
      if (b.printWebView(jobTitle(name)) === true) return true;
    } catch { /* 아래 대체로 */ }
  }
  root.classList.add('fit-width');
  if (mode === 'pdf' && pdfPost) {
    // 사본 붙이기: PDF가 다 만들어질 때까지 기다려 그 경로를 받는다.
    let cancelled = false;
    const p = startProgress({ title: t("PDF 만드는 중"), kind, onCancel: () => { cancelled = true; invoke('print_cancel').catch(() => {}); } });
    let native: false | { path?: string };
    try {
      native = await printNativeHwp(name, [w, h], anchor, p, () => cancelled, true, true);
    } finally {
      p.done();
    }
    if (native) return native.path && !cancelled ? postAndShare(native.path, name, anchor) : true;
  } else if (await printNative(null, name, anchor, [w, h], null, mode === 'pdf')) return true;
  root.classList.remove('fit-width');
  if (mode === 'pdf') { cleanup(); return false; }
  window.addEventListener('afterprint', cleanup, { once: true });
  window.print();
  return true;
}
