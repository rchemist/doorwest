// 앱 본체: HWP·HWPX 열기 → 표시 → 표 칸·본문 입력 → 원래 형식으로 저장.
// 화면 디자인은 "조용한 종이"(무채색 화면, 문서가 주인공). 측정 표시(mark)는 logcat 태그 "S0"로 남는다.
import './polyfills';
import { getVersion } from '@tauri-apps/api/app';
import '@fontsource/noto-sans-kr/400.css';
import '@fontsource/noto-sans-kr/700.css';
import '@fontsource/noto-serif-kr/400.css';
import '@fontsource/noto-serif-kr/700.css';
import init, { HwpDocument, setImageLoadedCallback } from '@rhwp/core';
import wasmUrl from '@rhwp/core/rhwp_bg.wasm?url';
import { invoke } from '@tauri-apps/api/core';
import { shareFile } from './share';
import { otherHwp, sendSheetHtml, sendSheetModel, stepSendFormat } from './send-sheet.ts';
import type { SendFormat } from './send-sheet.ts';
import { printHwp, printPdfFile, withPdfBuild, withPdfPost } from './print';
import { openAttachSheet } from './attach';
import { appendImagePages } from './attach-pdf';
import {
  importBytes,
  importIncoming,
  kindOf,
  sniffKind,
  listDocs,
  readDoc,
  saveDoc,
  shareCopy,
  shareBytes,
  outRead,
  docEdited,
} from './docs';
import { findInHwp, hwpPageText, maskedHwpBytes, summaryLine, summarize } from './send-check';
import { checkPdf } from './pdf-redact';
import { findInOffice, findInPages, maskedOfficeBytes, maskPrintPages } from './office-mask';
import { bindHwpReady, bindThumbCurrent, thumbAfterFirstPage, thumbAfterSave } from './thumbs.ts';
import type { DocMeta } from './docs';
import { setupFind } from './find';
import { searchPdf, searchPdfWhenReady } from './pdf-find.ts';
import { installBack } from './back';
import { cellParaEmpty, matchCellTextShape } from './cell-shape';
import { nextPaint, withProgress } from './progress';
import { isAndroidScan, preciseModelDelete, preciseModelStatus, scanAvailable, scanPaperToPdf } from './scan';
import { listenIncoming } from './incoming';
import { cellLabelHint, hideFillChips, myName, openMyInfoSheet, setChipDoc, settingsRowSubtitle, showFillChips } from './myinfo';
import { openFillSheet, scanSlots } from './fill-all';
import { findPdfSlots, type FillSlot, type PdfFillSlot } from './fill-match';
import { suggestSendName } from './filename';
import { openReportSheet } from './report';
import { openExternal } from './external';
import { showMacNotice } from './mac-notice';
import { setStoreUpdateOn, startStoreUpdate, storeUpdateOn } from './store-update';
import { openAiHandoffSheet } from './ai-handoff-sheet';
import { AI_SUMMARY_LIMIT, aiConfig, aiIsConnected, aiProviderName, aiSummaryPlan, aiSummarySystem, buildAiSendText } from './ai-client';
import { openAiConfirmSheet } from './ai-ask';
import { aiSettingsSubtitle, openAiConnectSheet } from './ai-connect-sheet';
import { setupReader } from './reader';
import { setupCalmView } from './calm-view';
import { fitCapsule } from './capsule-fit';
import { clearSummary, getSummary, saveSummary } from './ai-summary-store';
import { setupSummaryPanel, type SummaryPanel } from './ai-summary-panel';
import { openHwpSource } from './reader-hwp';
import { sourceText } from './ai-doc-text';
import { isImageOnly, openPdfSource, pieceText } from './reader-pdf';
import { openPdf, closePdf, pdfPassword, pdfState } from './pdf';
import { unlockPdf } from './pdf-lock';
import { hasDigitalSignature } from './pdf-signed';
import { clearDeadlineBand, startDeadlineScan } from './deadline';
import {
  closeOffice, isLegacy, isOffice, isTextOnly, officeCanEdit, officeCanRead, officeReadSource, officeCanRedo, officeCanUndo, officeDirty, officeIsOpen, officeRedo, officeReplaceAll,
  officeFirstPageSource, officeReplaceOne, officeReveal, officeSave, officeSearch, officeSetEditing, officeTap, officeUndo, officeViews,
  officePrintPages, onOfficeUndoStateChange, openOffice, printOffice, showUnsupported,
} from './office';
import { pdfPageEls, pdfPlaceSpot, pdfSignSpots, armPdfSign, fillPdfFields, finishPdfEdit, onPdfUndoStateChange, pdfCanRedo, pdfCanUndo, pdfDirty, pdfEditing, pdfFillTargets, pdfRedo, pdfTap, pdfUndo, savePdfEditSnapshot, setPdfTool, startPdfEdit } from './pdf-edit';
import { currentMark, markIcon, markInkHex, markPayload, markShort, openMarkSheet } from './mark';
import { loadPeople, docPerson } from './people-store';
import { clearSpots, findHwpSpots, placeX, showSpots, stampMmFor, type Spot } from './sign-spots';
import { openPhotoSheet } from './photo';
import { cellInner, findPhotoCells } from './photo-cell';
import { fitInside } from './photo-crop';
import { openSignSheet, placeSignature, type SignImage } from './sign';
import { noteSuccess } from './review';
import { trackKeyboard } from './keyboard';
import { backingScale, getScale, onScaleChange, resetZoom, setSurface } from './zoom';
import { deselectSign, hasSignSelection, initSignFloat, placeFloatingSign, selectSignAt } from './sign-float';
import { canRedo, canUndo, onUndoStateChange, recordEdit, redo as redoEdit, resetUndo, undo as undoEdit } from './undo';
import { refreshFavButton, wireFavButton } from './home-list';
import type { HomeActions } from './home-list';
import {
  closeSelectForBack, frameOnce, isSelected, isSelecting, leaveFolderScreen, loadHomeData, noteHomeHidden,
  openFolderMenuSheet, openMoveSheet, renderFolder as renderFolderView, renderHome as renderFolderHome,
  syncSections, toggleSel,
} from './folders-ui.ts';
import { moveDocs } from './docs.ts';
import sampleUrl from './samples/sample-form.pdf?url';
import sampleEnUrl from './samples/sample-form-en.pdf?url';

import { applyStatic, deviceLocale, getLocale, getLocaleChoice, intlLocale, LANGUAGES, setLocaleChoice, t, tc, tk, type LocaleChoice } from "./i18n.ts";

// 정적 문구(index.html의 data-i18n)는 기기가 영어면 여기서 한 번 바꾼다. 첫 DOM 사용보다 먼저다.
applyStatic();
// 네이티브(Rust·Android)가 직접 띄우는 문구도 앱 설정 언어를 따르게 알린다. 언어를 바꾸면 다시 불러오므로 여기 한 번이면 된다.
invoke('set_app_locale', { locale: getLocale() }).catch(() => {});

/** 견본 문서의 이름. 홈 목록에 이 이름으로 남는다. */
const SAMPLE_NAME = t("견본_체험학습신청서.pdf");
/** 영어 견본의 이름. ASCII라 번역 없이 둔다. */
const SAMPLE_EN_NAME = "Field-trip-form.pdf";

type Hit = {
  sectionIndex: number;
  paragraphIndex: number;
  charOffset: number;
  parentParaIndex?: number;
  controlIndex?: number;
  cellIndex?: number;
  cellPath?: { controlIndex: number; cellIndex: number; cellParaIndex: number }[];
  cursorRect?: { pageIndex: number; x: number; y: number; height: number };
};
type PageView = { el: HTMLDivElement; canvas: HTMLCanvasElement | null; w: number; h: number; drawn: boolean };
type Mode = 'system' | 'light' | 'dark';

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const pagesEl = $<HTMLElement>('pages');
const statusEl = $<HTMLElement>('doc-status');
const nameEl = $<HTMLElement>('doc-name');
const toastEl = $<HTMLElement>('toast');
const sheetEl = $<HTMLElement>('sheet');
const scrimEl = $<HTMLElement>('scrim');

let doc: HwpDocument | null = null;
let docName = '';
let currentDoc: DocMeta | null = null;
bindThumbCurrent(() => currentDoc); // 썸네일이 지금 연 문서를 안다
let views: PageView[] = [];
let editing = false;
let dirty = false;
// 서명 넣기 대기: 시트에서 "넣기"를 누른 뒤 문서를 다음에 누르는 자리에 놓는다.
let pendingSign: SignImage | null = null;
// 서명 도구에서 빈 자리를 다시 누르면 놓을 서명(지난번에 고른 것).
let lastSign: SignImage | null = null;
// 고치기 도구. 고치기에 들어오면 늘 '글자'에서 시작한다.
type Tool = 'text' | 'mark' | 'sign' | 'photo' | 'redact';
let tool: Tool = 'text';
let observer: IntersectionObserver | null = null;
let wasmReady: Promise<unknown> = Promise.resolve();

const mark = (label: string) => {
  const ms = Math.round(performance.now());
  console.log(`S0 ${label} js+${ms}ms`);
  invoke('mark', { label }).catch(() => {});
  return ms;
};

// 저장소 접근이 막힌 환경에서도 화면은 기본값으로 동작해야 한다.
const store = {
  get: (k: string) => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k: string, v: string) => { try { localStorage.setItem(k, v); } catch { /* 기억만 못 한다 */ } },
};

const toast = (msg: string) => {
  toastEl.textContent = msg;
  toastEl.hidden = false;
  clearTimeout((toast as any).t);
  (toast as any).t = setTimeout(() => (toastEl.hidden = true), 2600);
};

// ── 색 테마와 밝기 ────────────────────────────────────────────
const THEMES: [id: string, label: string, light: string, dark: string][] = [
  ['sunset', t("노을"), '#CC4419', '#CC4419'],
  ['indigo', t("쪽빛"), '#3355E0', '#3355E0'],
  ['pine', t("솔"), '#0B7F60', '#0B7F60'],
  ['plum', t("자두"), '#7A4FD0', '#7A4FD0'],
  ['ink', t("먹"), '#111113', '#5A5A60'],
];
const darkQuery = matchMedia('(prefers-color-scheme: dark)');
const theme = () => store.get('dw.theme') ?? 'sunset';
const mode = () => (store.get('dw.mode') as Mode | null) ?? 'system';
const isDark = () => mode() === 'dark' || (mode() === 'system' && darkQuery.matches);
function applyLook() {
  document.documentElement.dataset.theme = theme();
  document.documentElement.dataset.mode = isDark() ? 'dark' : 'light';
  // 상태·탐색 막대 글자색을 앱 밝기에 맞춘다(MainActivity.SystemBars).
  (window as any).DoorWestBars?.setDark(isDark());
}
darkQuery.addEventListener('change', applyLook);
applyLook();

// ── 화면 전환 ────────────────────────────────────────────────
type Screen = 'home' | 'viewer' | 'onboarding' | 'about';
let current: Screen = 'home';
// 홈 안에서 보고 있는 폴더(맨 위는 null). 폴더 화면도 #home 안에 그린다.
let folderRoute: string | null = null;
function show(id: Screen) {
  for (const s of ['home', 'viewer', 'onboarding', 'about']) $(s).hidden = s !== id;
  current = id;
  if (id === 'home') renderHome();
  else noteHomeHidden();
}
/** 폴더로 들어가거나 나온다(맨 위는 null). */
function enterFolder(id: string | null) {
  folderRoute = id;
  if (current === 'home') renderHome();
}

const ext = () => kindOf(docName);

// ── 홈 목록 ──────────────────────────────────────────────────
// 목록 그리기·밀기·꾹 누르기·즐겨찾기는 home-list.ts가 맡고, 이쪽에서는
// 문서를 여는 길과 지우기·공유·인쇄 뒷문만 넘긴다.
const homeActions: HomeActions = {
  openDoc: (meta) => {
    openDoc(meta).catch((err) => { // 작업 사본을 못 읽어도 여는 카드가 남지 않게 홈으로
      show('home');
      toast(t("문서를 열지 못했어요"));
      console.error('open doc failed', err);
    });
  },
  // 고치기: 문서를 열어 놓고 문서 화면의 고치기 단추와 같은 길로 들어간다.
  // 열지 못한 문서(알 수 없는 형식 등)면 고치기로 들어가지 않는다.
  openDocAndEdit: (meta) => { void openDoc(meta).then(() => { if (!$('capsule').hidden && !$('btn-edit').hidden) $('btn-edit').click(); }); },
  shareDoc: (meta) => { void openDoc(meta).then(() => $('btn-share').click()); },
  printDoc: (meta) => { void openDoc(meta).then(() => void printCurrent()); },
  onRemoved: (id) => { if (currentDoc?.id === id) { currentDoc = null; sumPanel.hide(); } clearSummary(id); },
  refresh: () => renderHome(),
  syncSections,
  toast,
  openSheet,
  closeSheet,
  openFolder: (f) => enterFolder(f.id),
  openMove: (metas, folders) => openMoveSheet(metas, folders),
  openFolderMenu: (f) => openFolderMenuSheet(f),
  selecting: isSelecting,
  selected: isSelected,
  toggleSelect: toggleSel,
};
frameOnce({ actions: homeActions, currentFolder: () => folderRoute, enterFolder, reload: () => renderHome() });

// 홈·폴더: 새로 고칠 때마다 Rust 저장소에서 다시 읽는다.
function renderHome() {
  loadHomeData()
    .then((data) => {
      if (current !== 'home') return;
      if (folderRoute == null) renderFolderHome(data);
      else renderFolderView(data, folderRoute);
    })
    .catch((e) => console.error('S0 recents', e));
}

/** [+].열기·스캔·견본으로 넣은 새 문서를 지금 보고 있는 폴더에 둔다(맨 위면 그대로). */
async function moveImportedIntoFolder(ids: string[]): Promise<void> {
  if (folderRoute == null || !ids.length) return;
  try {
    await moveDocs(ids, folderRoute);
  } catch (e) {
    toast(t("옮기지 못했어요"));
    console.error('S0 folder import move failed', e);
  }
}

// ── 문서 그리기 ──────────────────────────────────────────────
// rhwp 조판에 필요한 글자 폭 측정. WASM 초기화 전에 등록해야 한다.
let mctx: CanvasRenderingContext2D | null = null;
let lastFont = '';
(globalThis as any).measureTextWidth = (font: string, text: string) => {
  if (!mctx) mctx = document.createElement('canvas').getContext('2d');
  if (font !== lastFont) { mctx!.font = font; lastFont = font; }
  return mctx!.measureText(text).width;
};

function drawPage(i: number) {
  const v = views[i];
  if (!doc || v.drawn) return;
  const canvas = v.canvas ?? document.createElement('canvas');
  doc.renderPageToCanvas(i, canvas, backingScale(v.w, v.h)); // 확대해도 한 장의 픽셀 수는 상한 안에서
  if (!v.canvas) { v.el.appendChild(canvas); v.canvas = canvas; }
  v.drawn = true;
}

function dropPage(i: number) {
  const v = views[i];
  if (!v.canvas) return;
  v.canvas.width = 0; // 화면 밖 쪽의 비트맵 메모리를 돌려준다.
  v.canvas.height = 0;
  v.drawn = false;
}

function setStatus() {
  if (!doc) return;
  const state = editing ? t("고치는 중") : dirty ? t("고친 내용 있음") : t("읽기 전용");
  statusEl.textContent = `${state} · ${ext()} · ${t("{n}쪽", { n: doc.pageCount() })}`;
}

function layoutPages() {
  if (!doc) return;
  observer?.disconnect();
  pagesEl.replaceChildren();
  views = [];
  const n = doc.pageCount();
  let cssScale = 1;
  for (let i = 0; i < n; i++) {
    const info = JSON.parse(doc.getPageInfo(i));
    if (i === 0) { setSurface(hwpSurface, info.width); cssScale = getScale(); } // 폭 맞춤 × 확대 배수(zoom.ts)
    const el = document.createElement('div');
    el.className = 'page';
    el.dataset.page = String(i);
    el.style.width = `${info.width * cssScale}px`;
    el.style.height = `${info.height * cssScale}px`;
    pagesEl.appendChild(el);
    views.push({ el, canvas: null, w: info.width, h: info.height, drawn: false });
  }
  observer = new IntersectionObserver((entries) => {
    for (const e of entries) {
      const i = Number((e.target as HTMLElement).dataset.page);
      if (e.isIntersecting) drawPage(i); else dropPage(i);
    }
  }, { root: pagesEl, rootMargin: '100% 0px' });
  views.forEach((v) => observer!.observe(v.el));
  setStatus();
}

// 확대·축소(zoom.ts)가 쪽 크기를 바꾸고 다시 그릴 때 쓰는 연결점.
const hwpSurface = {
  count: () => views.length,
  el: (i: number) => views[i].el,
  size: (i: number): [number, number] => [views[i].w, views[i].h],
  drawn: (i: number) => views[i].drawn,
  redraw: (i: number) => { views[i].drawn = false; drawPage(i); },
  drop: dropPage,
};

function redrawAll() {
  views.forEach((v, i) => { if (v.drawn) { v.drawn = false; drawPage(i); } });
}

// 새 그림은 디코드가 끝나야 캔버스에 그려진다. 첫 그리기에서 빠진 그림은 로드 직후 한 번 더 그린다.
// 여러 그림이 한꺼번에 로드돼도 프레임당 한 번만 다시 그린다.
let imageRedrawQueued = false;
function onImageLoaded() {
  if (imageRedrawQueued) return;
  imageRedrawQueued = true;
  requestAnimationFrame(() => { imageRedrawQueued = false; redrawAll(); });
}

// 문서를 여는 동안: 쪽 모양 자리 위에 로딩 카드(종류·크기, 단계, 가벼운 말, 진행 막대).
// 해석·그리기는 화면을 붙잡으므로, 진행 막대는 "목표 지점까지 예상 시간 동안 차오르는" CSS 전환으로 움직인다.
// 전환은 합성 단계에서 돌아가서 화면이 붙잡혀 있어도 멈추지 않는다.
const fmtSize = (n: number) => (n >= 1 << 20 ? `${(n / (1 << 20)).toFixed(1)}MB` : `${Math.max(1, Math.round(n / 1024))}KB`);
function showLoading(name: string, size = 0) {
  setEditing(false);
  docName = name;
  nameEl.textContent = name;
  statusEl.textContent = t("여는 중");
  $('capsule').hidden = true;
  $('btn-edit').hidden = false; // PDF에서 숨겼던 고치기를 되돌린다.
  pagesEl.innerHTML = `<div class="loading">
      <div class="skeleton"><i></i><i></i><i style="width:84%"></i><i class="box"></i><i style="width:40%;align-self:center"></i></div>
      <div class="load-card" role="status" aria-live="polite">
        <div class="lc-head"><span class="lc-kind">${kindOf(name)}</span><span class="lc-size">${size ? fmtSize(size) : ''}</span></div>
        <div class="lc-steps" aria-hidden="true"><i></i><i></i><i></i></div>
        <p class="lc-line" id="load-step">${t("문서를 여는 중")}</p>
        <div class="lc-bar"><span id="load-bar"></span></div>
      </div>
    </div>`;
  show('viewer');
  setBar(0.12, 500);
}

function setBar(to: number, ms: number) {
  const bar = document.getElementById('load-bar');
  if (!bar) return;
  bar.style.transitionDuration = `${Math.round(ms)}ms`;
  bar.style.transform = `scaleX(${to})`;
}

// 직전에 연 문서의 실제 시간(1KB당 ms)을 기억해 다음 예상에 쓴다. 처음엔 기준 기기(Mi 8) 측정값.
const est = {
  get: (k: string, d: number) => Number(store.get('dw.est.' + k)) || d,
  set: (k: string, v: number) => store.set('dw.est.' + k, String(Math.round(v * 100) / 100)),
};

const LOAD_LINES: string[][] = [
  [t("문 여는 중… 끼이익"), t("열쇠 꾸러미에서 맞는 열쇠 찾는 중"), t("돋보기 닦는 중"), t("안경 고쳐 쓰는 중")],
  [t("글자들 줄 세우는 중"), t("표 칸 개수 세는 중 (하나, 둘, 셋…)"), t("결재란 슬쩍 엿보는 중"), t("도장 자국 피해 가는 중"), t("깨알 같은 각주 읽는 중")],
  [t("{n}쪽짜리네요. 첫 장 펴는 중"), t("접힌 모서리 펴는 중 · 전체 {n}쪽"), t("잉크 마르기 기다리는 중 · 전체 {n}쪽"), t("종이 다림질하는 중 · 전체 {n}쪽")],
];
const LOAD_STEPS = LOAD_LINES.length;
// 단계 표시를 바꾸고, 진행 막대를 다음 목표까지 예상 시간 동안 차오르게 한 뒤, 그 상태가 화면에 그려지도록 한 프레임 양보한다.
async function loadStep(n: number, barTo: number, barMs: number, pages = 0) {
  const el = document.getElementById('load-step');
  const pool = LOAD_LINES[n - 1];
  const line = pool[Math.floor(Math.random() * pool.length)].replace('{n}', String(pages));
  if (el) el.textContent = `${n}/${LOAD_STEPS} · ${line}`;
  document.querySelectorAll('.lc-steps i').forEach((d, i) => d.classList.toggle('on', i < n));
  setBar(barTo, barMs);
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 0))));
}

async function openBytes(name: string, bytes: Uint8Array) {
  // PDF는 PDF.js로 보고, 고치기(양식·서명)는 pdf-edit.ts가 맡는다. 이전 HWP 문서는 내려 놓는다.
  const kind = kindOf(name);
  if (kind !== 'HWP' && kind !== 'HWPX') { doc?.free(); doc = null; closePdf(); closeOffice(); }
  if (kind === 'PDF') { await openPdf(name, bytes, { showLoading, loadStep, toast, askPassword, cancelToHome: () => show('home') }); return; }
  // 이름과 내용이 어긋난 Office 문서(.doc인데 안은 DOCX ZIP, .docx인데 안은 옛 OLE 따위)는 내용이 가리키는 형식으로 다시 연다.
  if (isOffice(kind)) {
    const zip = bytes[0] === 0x50 && bytes[1] === 0x4b;
    const ole = bytes[0] === 0xd0 && bytes[1] === 0xcf && bytes[2] === 0x11 && bytes[3] === 0xe0;
    if ((isLegacy(kind) && zip) || (!isLegacy(kind) && ole)) {
      const real = sniffKind(bytes);
      if (real && real !== kind && isOffice(real)) { docName = `${name.replace(/\.[^.]+$/, '')}.${real.toLowerCase()}`; await openBytes(docName, bytes); return; }
    }
  }
  // Office(DOCX·XLSX·PPTX): 형식 모듈이 고치기를 줄 때만 '고치기'를 보인다(office.ts).
  if (isOffice(kind)) { if (await openOffice(name, bytes, { showLoading, loadStep, toast, changed: () => find.refresh() })) $('btn-edit').hidden = !officeCanEdit(); return; }
  if (kind === '?') {
    // 확장자가 없거나 틀린 파일은 내용으로 종류를 짐작해 그 이름으로 다시 연다(공유할 때도 맞는 형식으로 나간다).
    const guess = sniffKind(bytes);
    if (guess && guess !== '?') { docName = `${name}.${guess.toLowerCase()}`; await openBytes(docName, bytes); return; }
    showUnsupported(name);
    return;
  }
  const kb = Math.max(1, bytes.length / 1024);
  if (!document.getElementById('load-bar')) showLoading(name, bytes.length);
  const sizeEl = document.querySelector('.lc-size');
  if (sizeEl) sizeEl.textContent = fmtSize(bytes.length);
  await loadStep(1, 0.25, 600);
  await wasmReady;
  // 예상 시간보다 조금 길게 잡아 막대가 목표에 먼저 닿아 멈춰 보이지 않게 한다.
  await loadStep(2, 0.72, Math.min(12000, 800 + kb * est.get('parse', 10.5)) * 1.15);
  const t0 = performance.now();
  resetUndo(doc); // 이전 문서의 되돌리기 자리를 거둔다(스냅샷도 저장소에서 치운다)
  doc?.free();
  doc = null;
  closePdf(); // 이전에 열었던 PDF가 있으면 워커 메모리를 내려 놓는다.
  resetZoom(); // 새 문서는 폭 맞춤부터
  closeOffice(); // 이전에 열었던 Office 문서의 DOM·object URL도 거둔다.
  try {
    doc = new HwpDocument(bytes);
  } catch (e) {
    statusEl.textContent = t("열 수 없는 문서");
    pagesEl.replaceChildren();
    toast(t("이 문서는 열 수 없어요"));
    console.error('S0 open failed', e);
    return;
  }
  const t1 = performance.now();
  mark('parsed');
  est.set('parse', Math.max(1, (t1 - t0 - 800) / kb));
  await loadStep(3, 0.96, est.get('draw', 1250) * 1.15, doc.pageCount());
  layoutPages();
  mark('laid_out');
  drawPage(0);
  void thumbAfterFirstPage(() => views[0]?.canvas ?? null); // 썸네일: 한가할 때 첫 쪽을 저장
  const t2 = performance.now();
  est.set('draw', t2 - t1);
  $('capsule').hidden = false;
  mark('first_page');
  console.log(`S0 parse=${Math.round(t1 - t0)}ms layout+page0=${Math.round(t2 - t1)}ms pages=${doc.pageCount()} bytes=${bytes.length}`);
  dirty = false;
  setStatus();
  refreshFillBanner();
}

// 문서 하나를 연다: 작업 사본의 바이트를 읽어 그린다.
async function openDoc(meta: DocMeta) {
  currentDoc = meta;
  reader.close(false); // 앞 문서의 읽기 화면을 거둔다
  sumPanel.hide(); // 앞 문서의 요약 패널을 거둔다
  syncReaderBtn();
  setChipDoc(meta.id);
  refreshFavButton($<HTMLButtonElement>('btn-fav'), meta); // 상단 별을 이 문서의 즐겨찾기 상태로
  clearDeadlineBand(); // 앞 문서의 기한 띠를 거둔다
  showLoading(meta.name, meta.size);
  const buf = await readDoc(meta.id);
  mark('bytes_ready');
  await openBytes(meta.name, new Uint8Array(buf));
  syncReaderBtn(); // 머리글 읽기 단추(읽을 수 있는 형식에서만)
  // AI가 연결돼 있고 글을 읽을 수 있는 문서면 오른쪽 가장자리에 "AI 요약" 탭을 처음부터 둔다.
  void aiIsConnected().then((ok) => { if (currentDoc?.id === meta.id) sumPanel.setReady(ok && readable()); }).catch(() => {});
  requestAnimationFrame(() => layoutCapsule());
  // 첫 쪽을 그린 뒤 한가할 때 제출 기한을 찾는다. 글자를 못 얻는 형식·못 찾은 문서는 조용히 건너뛴다.
  void startDeadlineScan({
    id: meta.id,
    name: meta.name,
    getText: deadlineText,
    isCurrent: () => currentDoc?.id === meta.id,
    toast,
    openSheet,
    closeSheet,
  });
}

const PAGE_CAP = 100; // 기한은 앞쪽에 있다. 아주 긴 문서는 앞 100쪽만 훑는다.

// 열린 문서의 전체 글자(기한 찾기용). 형식별 기존 경로: HWP는 쪽 SVG 글자(보내기 전 점검과 같음), PDF는 PDF.js 글자 조각,
// Office는 화면에 그려진 글자. 쪽 사이마다 yieldNow로 화면에 양보한다. 못 얻으면 null.
// AI에게 보낼 글(요약·넘기기): 읽기 화면과 같은 구조 소스(문단·표)에서 뽑아 띄어쓰기·줄바꿈을 살린다.
// PDF도 읽기 화면의 문단 묶기를 쓴다. 구조로 못 읽는 형식(구형 Office·시트·슬라이드)은 기한 찾기와 같은 글자 경로를 쓴다.
async function aiDocText(): Promise<string | null> {
  const yieldNow = () => new Promise<void>((r) => setTimeout(r, 0));
  const kind = ext();
  let src: import('./reader-model').ReadSource | null = null;
  try {
    if (officeIsOpen()) src = officeCanRead() ? officeReadSource(() => '') : null;
    else if (doc && (kind === 'HWP' || kind === 'HWPX')) src = openHwpSource(doc);
    else if (kind === 'PDF' && pdfState()) src = openPdfSource(pdfState()!.pdf);
    if (src) {
      // 요약은 넘기기보다 넓게 보낸다(AI_SUMMARY_LIMIT). 넘기기는 보낼 때 3만 자로 다시 자른다.
      const text = await sourceText(src, AI_SUMMARY_LIMIT + 1000, yieldNow);
      if (text.trim()) return text;
    }
  } catch (e) { console.error('S0 ai text failed', e); }
  finally { src?.dispose(); }
  return deadlineText(yieldNow);
}

async function deadlineText(yieldNow: () => Promise<void>): Promise<string | null> {
  const kind = ext();
  if (officeIsOpen()) return pagesEl.textContent ?? '';
  if (kind === 'PDF') {
    const st = pdfState();
    if (!st) return null;
    const out: string[] = [];
    for (let p = 1; p <= Math.min(st.pdf.numPages, PAGE_CAP); p++) {
      if (pdfState()?.pdf !== st.pdf) return null;
      const tc = await (await st.pdf.getPage(p)).getTextContent();
      let t = '';
      for (const raw of tc.items as unknown[]) {
        const it = raw as Partial<{ str: unknown; hasEOL: unknown }> | null;
        if (it && typeof it.str === 'string') t += pieceText(it.str);
        if (it?.hasEOL) t += '\n';
      }
      out.push(t);
      await yieldNow();
    }
    return out.join('\n');
  }
  if (doc && (kind === 'HWP' || kind === 'HWPX')) {
    const d = doc;
    const out: string[] = [];
    for (let i = 0; i < Math.min(d.pageCount(), PAGE_CAP); i++) {
      if (doc !== d) return null;
      out.push(hwpPageText(d, i));
      await yieldNow();
    }
    return out.join('\n');
  }
  return null;
}

// ── 고치기 ──────────────────────────────────────────────────
// 누른 곳에 입력 칸을 띄우고, 입력이 끝나면(Enter·포커스 해제) 문서에 넣는다.
// 한글 조합은 OS 입력기와 <input>이 처리하므로 조합 도중의 글자가 문서에 들어가지 않는다.
function openInput(pageIdx: number, x: number, y: number) {
  if (!doc) return;
  const hit: Hit = JSON.parse(doc.hitTest(pageIdx, x, y));
  const v = views[pageIdx];
  let box = { x: x - 60, y: y - 18, w: 160, h: 36 };
  if (hit.cellPath && hit.cellPath.length === 1 && hit.controlIndex !== undefined) {
    try {
      const cells = JSON.parse(doc.getTableCellBboxesAtPage(hit.sectionIndex, hit.parentParaIndex!, hit.controlIndex, pageIdx));
      const c = cells.find((k: any) => k.cellIdx === hit.cellIndex);
      if (c) box = { x: c.x, y: c.y, w: c.w, h: c.h };
    } catch { /* 셀 경계를 못 얻으면 누른 위치에 띄운다 */ }
  } else if (hit.cursorRect) {
    box = { x: hit.cursorRect.x, y: hit.cursorRect.y - 4, w: Math.max(160, v.w * 0.5), h: hit.cursorRect.height + 8 };
  }
  const input = document.createElement('input');
  input.className = 'cell-input';
  const place = () => {
    const s = getScale();
    input.style.left = `${box.x * s}px`;
    input.style.top = `${box.y * s}px`;
    input.style.width = `${Math.max(box.w * s, 120)}px`;
    input.style.height = `${Math.max(box.h * s, 36)}px`;
  };
  place();
  const offScale = onScaleChange(place); // 확대·돌림에도 칸 위에 붙어 있게
  input.placeholder = hit.cellPath ? t("칸에 넣을 글자") : t("넣을 글자");
  input.setAttribute('aria-label', hit.cellPath ? t("칸에 넣을 글자") : t("넣을 글자")); // Q5: 자리표시만 두면 이름 없는 입력이 된다
  v.el.appendChild(input);
  input.focus();
  showFillChips(input, cellLabelHint(doc, hit, pageIdx));
  let done = false;
  const commit = () => {
    if (done) return;
    done = true;
    offScale();
    const text = input.value;
    input.remove();
    hideFillChips();
    if (text) insertAtHit(hit, text);
  };
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) commit(); });
  input.addEventListener('blur', commit);
}

// 누른 자리(hitTest 결과)에 글자를 넣는다. 칸이면 칸 글자, 아니면 본문 글자. 되돌리기 한 칸.
function insertAtHit(hit: Hit, text: string) {
  if (!doc) return;
  recordEdit(doc); // 바꾸기 직전의 모습을 되돌리기 대열에 남긴다
  const t = performance.now();
  const wasEmpty = !!hit.cellPath && cellParaEmpty(doc, hit.sectionIndex, hit.parentParaIndex!, hit.cellPath);
  const res = hit.cellPath
    ? doc.insertTextInCellByPath(hit.sectionIndex, hit.parentParaIndex!, JSON.stringify(hit.cellPath), hit.charOffset, text)
    : doc.insertText(hit.sectionIndex, hit.paragraphIndex, hit.charOffset, text);
  const r = JSON.parse(res);
  const ok = r.ok !== false;
  // 빈 칸에 넣은 글자는 칸·줄의 가까운 글자 모양을 따른다(cell-shape.ts).
  if (ok && hit.cellPath) matchCellTextShape(doc, hit.sectionIndex, hit.parentParaIndex!, hit.cellPath, hit.charOffset, (r.charOffset ?? hit.charOffset + text.length) - hit.charOffset, wasEmpty);
  if (doc.pageCount() !== views.length) layoutPages(); else redrawAll();
  find.refresh(); // 글자가 바뀌었으니 찾기 결과도 다시 얹는다.
  console.log(`S0 insert ok=${ok} ms=${Math.round(performance.now() - t)} cell=${!!hit.cellPath}`);
  dirty = true;
  setStatus();
}

// 표시 도구(HWP·HWPX): 날짜는 글자로, ✓는 양식 체크 칸이나 □ 글자를 먼저 바꾸고, 그 밖은 그림으로 띄워 놓는다.
const BOX_OFF = '□☐';
const BOX_ON = '☑■▣';
async function markAt(pageIdx: number, x: number, y: number) {
  if (!doc) return;
  const p = markPayload();
  const hit: Hit = JSON.parse(doc.hitTest(pageIdx, x, y));
  if (typeof p === 'string') {
    // 날짜를 앞 글자에 붙여 넣지 않는다: "(인)2026." → "(인) 2026."
    const prev = hit.charOffset > 0 ? readChar(hit, hit.charOffset - 1) : '';
    insertAtHit(hit, prev && !/\s/.test(prev) ? ` ${p}` : p);
    return;
  }
  if (currentMark().kind === 'check' && (toggleFormCheck(pageIdx, x, y) || toggleBoxGlyph(hit))) {
    if (doc.pageCount() !== views.length) layoutPages(); else redrawAll();
    find.refresh();
    dirty = true;
    setStatus();
    return;
  }
  pendingSign = p;
  await placeSignAt(pageIdx, x, y);
}

// 양식 개체 체크 칸이면 값을 바꾼다(파일에 값으로 남아 상대 PC에서도 그대로다).
function toggleFormCheck(pageIdx: number, x: number, y: number): boolean {
  if (!doc) return false;
  try {
    const fo = JSON.parse(doc.getFormObjectAt(pageIdx, x, y));
    if (!fo.found || !/check/i.test(String(fo.formType))) return false;
    recordEdit(doc);
    const on = Number(fo.value) ? 0 : 1;
    return JSON.parse(doc.setFormValue(fo.sec, fo.para, fo.ci, JSON.stringify({ value: on }))).ok !== false;
  } catch { return false; }
}

// 누른 자리 바로 앞뒤 글자가 □면 ▣로, ☑·■·▣면 □로 바꾼다. 문서 흐름은 그대로다.
// ▣는 □와 같은 도형 글꼴 묶음이라 대체 글꼴로 그려져도 크기가 맞는다(☑는 작게 그려지는 글꼴이 많다).
// 누른 자리의 글자 한 개(칸이면 칸 글자). 못 읽으면 빈 문자열.
function readChar(hit: Hit, off: number): string {
  if (!doc || off < 0) return '';
  try {
    return hit.cellPath?.length
      ? doc.getTextInCellByPath(hit.sectionIndex, hit.parentParaIndex!, JSON.stringify(hit.cellPath), off, 1)
      : doc.getTextRange(hit.sectionIndex, hit.paragraphIndex, off, 1);
  } catch { return ''; }
}

function toggleBoxGlyph(hit: Hit): boolean {
  if (!doc) return false;
  const inCell = !!hit.cellPath?.length;
  const read = (off: number) => readChar(hit, off);
  for (const off of [hit.charOffset, hit.charOffset - 1]) {
    const ch = read(off);
    const to = BOX_OFF.includes(ch) && ch ? '▣' : BOX_ON.includes(ch) && ch ? '□' : '';
    if (!to) continue;
    recordEdit(doc);
    try {
      if (inCell) {
        const path = JSON.stringify(hit.cellPath);
        doc.deleteTextInCellByPath(hit.sectionIndex, hit.parentParaIndex!, path, off, 1);
        doc.insertTextInCellByPath(hit.sectionIndex, hit.parentParaIndex!, path, off, to);
      } else {
        doc.deleteText(hit.sectionIndex, hit.paragraphIndex, off, 1);
        doc.insertText(hit.sectionIndex, hit.paragraphIndex, off, to);
      }
      return true;
    } catch { return false; }
  }
  return false;
}

// "(인)·(서명)" 자리를 찾아 맥박 표시를 띄운다. 표시를 누르면 그 글자 가운데에 놓는다. 못 찾으면 아무것도 안 한다.
// 도장은 글자 높이의 2.2배로 놓되 너무 작아지지 않게 12mm 아래로는 줄이지 않는다.
async function armSpots(sign: SignImage) {
  if (officeIsOpen()) return;
  const isPdf = ext() === 'PDF';
  try {
    const photo = sign.desc === '사진';
    // 사진은 "사진" 라벨 칸(HWP)만 찾는다. PDF에는 칸 표지가 없다.
    const spots = photo ? (isPdf || !doc ? [] : findPhotoCells(doc)) : isPdf ? await pdfSignSpots() : doc ? findHwpSpots(doc) : [];
    if (!spots.length || tool !== (photo ? 'photo' : 'sign')) return;
    const what = photo ? '사진' : sign.desc === '도장' ? '도장' : '서명';
    const n = showSpots(spots, isPdf ? pdfPageEls : () => views.map((v) => v.el), getScale, (s: Spot) => {
      const sized: SignImage = sign.desc === '도장' ? { ...sign, wMm: Math.max(12, stampMmFor(s.h)) } : sign;
      clearSpots();
      // "Signature:" 같은 라벨 자리는 놓을 것의 왼쪽 끝을 라벨 뒤에 맞춘다(폭: PDF는 pt, HWP는 96dpi px).
      const wMm = sized.wMm ?? 30;
      const x = placeX(s, (wMm / 25.4) * (isPdf ? 72 : 96));
      if (isPdf) { pdfPlaceSpot(s.page, x, s.cy, sized); return; }
      pendingSign = sized;
      void withProgress({ title: what === '사진' ? t("사진 넣는 중") : what === '도장' ? t("도장 넣는 중") : t("서명 넣는 중") }, () => placeSignAt(s.page, x, s.cy));
    }, photo ? t("사진") : undefined);
    if (n) toast(what === '사진' ? t("사진을 넣을 자리를 {n}곳 찾았어요 · 깜빡이는 곳을 누르세요", { n }) : what === '도장' ? t("도장을 넣을 자리를 {n}곳 찾았어요 · 깜빡이는 곳을 누르세요", { n }) : t("서명을 넣을 자리를 {n}곳 찾았어요 · 깜빡이는 곳을 누르세요", { n }));
  } catch (e) { console.error('S0 sign spots failed', e); }
}

// 사진을 놓을 칸의 안쪽 크기에 맞춘 사진(wMm 조정)과 가로 가운데 맞춤 오프셋. 칸이 아니면 null.
function photoCellFit(pageIdx: number, hit: Hit, photo: SignImage): { sign: SignImage; offXHu: number } | null {
  if (!doc || !hit.cellPath?.length) return null;
  const inner = cellInner(doc, pageIdx, hit);
  if (!inner) return null;
  const f = fitInside(inner.wHu, inner.hHu, photo.wPx / Math.max(1, photo.hPx));
  return { sign: { ...photo, wMm: (f.w * 25.4) / 7200 }, offXHu: Math.max(0, Math.round((inner.wHu - f.w) / 2)) };
}

// 서명 배치: 대기 중인 서명을 누른 자리에 넣는다(hitTest → insertPicture·insertPictureInCell은 sign.ts).
async function placeSignAt(pageIdx: number, x: number, y: number) {
  if (!doc || !pendingSign) return;
  const t0 = performance.now();
  try {
    // 종이 위에 띄워 놓는다(sign-float). 본문을 밀지 않는 자리를 못 찾으면 예전처럼 글자 자리에 넣는다.
    const hit0: Hit = JSON.parse(doc.hitTest(pageIdx, x, y));
    // 사진을 표 칸에 놓으면 칸 안쪽에 꽉 맞춰 칸 그림으로 넣는다. 칸이 아니거나 너무 좁으면 띄워 놓는다.
    const fit = pendingSign.desc === '사진' ? photoCellFit(pageIdx, hit0, pendingSign) : null;
    const floated = fit ? false : await placeFloatingSign(doc, pageIdx, x, y, pendingSign);
    const hit: Hit = fit ? hit0 : JSON.parse(doc.hitTest(pageIdx, x, y));
    const ok = floated || (fit ? placeSignature(doc, hit, fit.sign, fit.offXHu) : placeSignature(doc, hit, pendingSign));
    console.log(`S0 sign ok=${ok} float=${floated} ms=${Math.round(performance.now() - t0)} cell=${!!hit.cellPath}`);
    if (!ok) { toast(t("이 자리에는 넣을 수 없어요")); return; } // 실패해도 대기 상태를 유지해 다른 자리를 누르게 한다
    const what = pendingSign.desc ?? '서명';
    pendingSign = null;
    clearSpots();
    if (!floated) { if (doc.pageCount() !== views.length) layoutPages(); else redrawAll(); }
    dirty = true;
    setStatus();
    if (what === '사진') toast(floated ? t("끌어서 옮기고, 모서리로 크기를 바꿀 수 있어요") : t("사진을 넣었어요"));
    else if (what === '서명') toast(floated ? t("끌어서 옮기고, 모서리로 크기를 바꿀 수 있어요") : t("서명을 넣었어요"));
  } catch (e) {
    console.error('S0 sign place failed', e);
    toast(t("이 자리에는 넣을 수 없어요"));
  }
}

pagesEl.addEventListener('click', (e) => {
  if (!editing || (e.target as HTMLElement).classList.contains('cell-input')) return;
  if (officeIsOpen()) { officeTap(e); return; } // Office는 office.ts가 자리를 찾아 입력 칸을 띄운다.
  const pageEl = (e.target as HTMLElement).closest('.page') as HTMLElement | null;
  if (!pageEl) return;
  const r = pageEl.getBoundingClientRect();
  const pageIdx = Number(pageEl.dataset.page);
  const x = (e.clientX - r.left) / getScale();
  const y = (e.clientY - r.top) / getScale();
  if (ext() === 'PDF') { pdfTap(pageIdx, e); return; } // PDF는 pdf-edit가 도구에 따라 처리한다
  if (pendingSign) { void withProgress({ title: t("서명 넣는 중") }, () => placeSignAt(pageIdx, x, y)); return; }
  if (hasSignSelection()) { deselectSign(); return; } // 다른 곳을 누르면 고르기만 푼다
  if (doc && selectSignAt(pageIdx, x, y)) return; // 놓인 것을 누르면 도구와 관계없이 고른다
  if (tool === 'mark') { void markAt(pageIdx, x, y); return; }
  if (tool === 'sign' || tool === 'photo') {
    if (!lastSign) { toast(tool === 'photo' ? t("아래 사진을 눌러 사진을 고르세요") : t("아래 서명을 눌러 서명을 고르세요")); return; }
    pendingSign = lastSign;
    void withProgress({ title: tool === 'photo' ? t("사진 넣는 중") : t("서명 넣는 중") }, () => placeSignAt(pageIdx, x, y));
    return;
  }
  openInput(pageIdx, x, y);
});

function setEditing(on: boolean) {
  editing = on;
  if (on) reader.close(false); // 고치는 중에는 읽기 화면을 쓰지 않는다
  if (!on) { pendingSign = null; lastSign = null; deselectSign(); clearSpots(); document.body.classList.remove('tool-redact'); }
  document.body.classList.toggle('editing', on);
  $('btn-done').hidden = !on;
  if (on) { setTool('text'); firstToolHint(); }
  $('btn-undo').hidden = !on;
  $('btn-redo').hidden = !on;
  $('right-spacer').hidden = on;
  syncReaderBtn(); // 고치는 중에는 머리글 읽기 단추가 없다
  if (!on) { hideFillChips(); requestAnimationFrame(() => layoutCapsule()); } // 고치기를 마치면 칩도 거둔다.
  refreshFillBanner();
  refreshUndoButtons(); // 고치기에 들어오거나 나올 때 문서 종류에 맞는 막힘 상태로 바로잡는다.
  find.syncReplace(); // 고치기 여부가 바뀌었으니 찾기 막대의 바꾸기 칸도 맞춘다.
  if (officeIsOpen()) officeSetEditing(on);
  setStatus();
}

// ── 한 번에 채우기 ──────────────────────────────────────
// 고치는 중이고 HWP·HWPX에서 채울 칸을 찾으면 아래에 "N칸을 채울 수 있어요" 띠를 띄운다.
let fillSlots: (FillSlot | PdfFillSlot)[] = [];
const fillBanner = document.createElement('button');
fillBanner.type = 'button';
fillBanner.id = 'fill-banner';
fillBanner.className = 'cap primary';
fillBanner.hidden = true;
document.body.appendChild(fillBanner);
function refreshFillBanner() {
  if (editing && !officeIsOpen() && doc && (ext() === 'HWP' || ext() === 'HWPX')) fillSlots = scanSlots(doc);
  else if (editing && ext() === 'PDF' && pdfEditing()) {
    try { fillSlots = findPdfSlots(pdfFillTargets()); } catch { fillSlots = []; }
  } else fillSlots = [];
  fillBanner.hidden = fillSlots.length === 0;
  fillBanner.textContent = t("{n}칸을 채울 수 있어요 · 미리 보기", { n: fillSlots.length });
}
fillBanner.addEventListener('click', () => {
  fillBanner.hidden = true; // 시트 위에 겹치지 않게
  openFillSheet({
    doc: () => doc, openSheet, closeSheet, toast, recordEdit,
    fillPdfValues: (vals) => fillPdfFields(vals),
    afterEdit: () => {
      if (ext() === 'PDF') { refreshUndoButtons(); refreshFillBanner(); return; }
      if (doc && doc.pageCount() !== views.length) layoutPages(); else redrawAll();
      find.refresh(); dirty = true; setStatus(); refreshFillBanner();
    },
    scrollToPage: (i) => {
      closeSheet(); refreshFillBanner();
      if (ext() === 'PDF') pdfState()?.pageEls[i]?.scrollIntoView({ block: 'center' });
      else views[i]?.el.scrollIntoView({ block: 'center' });
    },
  }, fillSlots);
});

// 저장 버튼은 없다. 고치기를 마치면 작업 사본을 원래 형식으로 저장한다. 받은 원본은 그대로 남는다.
async function saveWorkingCopy(): Promise<string | null> {
  if (officeIsOpen()) {
    if (!currentDoc) return null;
    const saved = await officeSave((b) => saveDoc(currentDoc!.id, b));
    if (saved != null) void thumbAfterSave(officeFirstPageSource); // 바뀐 첫 쪽으로 썸네일을 다시 만든다
    return saved;
  }
  if (!doc || !currentDoc) return null;
  const t = performance.now();
  const bytes = ext() === 'HWPX' ? doc.exportHwpx() : doc.exportHwp();
  const path = await saveDoc(currentDoc.id, bytes);
  void thumbAfterSave(() => views[0]?.canvas ?? null); // 바뀐 첫 쪽으로 썸네일을 다시 만든다
  console.log(`S0 save ms=${Math.round(performance.now() - t)} bytes=${bytes.length} path=${path}`);
  dirty = false;
  return path;
}

$('btn-edit').addEventListener('click', () => {
  setEditing(true);
  // PDF 칸 읽기는 비동기라(글자 조각·주석) 다 읽은 뒤에 띠를 다시 본다.
  if (ext() === 'PDF') void startPdfEdit({ toast }).then(() => refreshFillBanner());
});

// ── 고치기 도구 막대 ─────────────────────────────────────────
const toolButtons = Array.from(document.querySelectorAll<HTMLButtonElement>('#toolbar .tool'));
const NOT_HERE = t("Word·Excel·PowerPoint 문서에는 아직 표시·서명·사진을 넣을 수 없어요");
// 직접 가리기는 PDF만. HWP·Office는 흐리게 두고 누르면 보낼 때 자동 가림을 알려 준다.
const REDACT_NOT_HERE = t("직접 가리기는 PDF에서 돼요. 이 문서는 공유할 때 주민번호·계좌번호를 찾아 가려 드려요");
const toolOff = (t: string | undefined) => (t === 'redact' ? ext() !== 'PDF' : officeIsOpen() && t !== 'text');
// 도구 막대 표시 아이콘은 고른 표시 모양·잉크 색 그대로다. 표시를 다시 눌러 다른 모양을 골랐는데
// 글자만 달라지면 바뀐 줄 모른다. 아이콘은 고정 폭 칸에 그려 도구 막대가 흔들리지 않게 한다.
function paintMarkTool() {
  const mark = currentMark();
  $('tool-mark-ico').innerHTML = `${markIcon(mark.kind)}<i class="tool-ink" style="--dot:${markInkHex()}"></i>`;
}
paintMarkTool();
function setTool(nt: Tool) {
  tool = nt;
  if (nt !== 'sign' && nt !== 'photo') { pendingSign = null; clearSpots(); }
  if (hasSignSelection()) deselectSign();
  for (const b of toolButtons) {
    b.setAttribute('aria-pressed', String(b.dataset.tool === nt));
    b.classList.toggle('off', toolOff(b.dataset.tool)); // 형식이 못 하는 도구는 흐리게(숨기지 않는다)
  }
  document.body.classList.toggle('tool-redact', nt === 'redact');
  $('tool-mark-label').textContent = markShort() === '날짜' ? t("날짜") : t("표시 {mark}", { mark: markShort() });
  paintMarkTool();
  if (ext() === 'PDF') setPdfTool(nt, markPayload);
}
function firstToolHint() {
  if (store.get('dw.hint.tools')) return;
  store.set('dw.hint.tools', '1');
  toast(t("아래 도구를 고르고 문서를 누르세요"));
}
for (const b of toolButtons) b.addEventListener('click', () => {
  const picked = b.dataset.tool as Tool;
  if (picked === 'redact' && toolOff(picked)) { toast(REDACT_NOT_HERE); return; }
  if (picked !== 'text' && officeIsOpen()) { toast(NOT_HERE); return; }
  if (picked === 'text') { setTool('text'); return; }
  if (picked === 'redact') { setTool('redact'); toast(t("가릴 곳을 손가락으로 끌어 덮으세요")); return; }
  if (picked === 'mark') {
    // 이미 표시 도구면 ✓·○·✕·날짜·잉크 고르기, 아니면 지난번 표시로 바로.
    if (tool === 'mark') { openMarkSheet({ openSheet, closeSheet }, () => { setTool('mark'); toast(markShort() === '날짜' ? t("날짜를 놓을 자리를 누르세요") : t("{mark}를 놓을 자리를 누르세요", { mark: markShort() })); }, paintMarkTool); return; }
    setTool('mark');
    toast(markShort() === '날짜' ? t("오늘 날짜를 놓을 자리를 누르세요 · 한 번 더 누르면 바꿔요") : t("{mark}를 놓을 자리를 누르세요 · 한 번 더 누르면 바꿔요", { mark: markShort() }));
    return;
  }
  // 사진: 고르거나 찍어 자른 뒤 놓을 준비를 한다. 문서에 사진 칸이 있으면 그 칸의 비율로 자른다.
  if (picked === 'photo') {
    openPhotoSheet({
      openSheet, closeSheet, toast,
      ratio: () => (doc && ext() !== 'PDF' ? findPhotoCells(doc)[0]?.ratio ?? null : null),
      onReady: (photo) => {
        setTool('photo');
        lastSign = photo;
        if (ext() === 'PDF') armPdfSign(photo); else { pendingSign = photo; toast(t("사진을 넣을 자리를 누르세요")); }
        void armSpots(photo);
      },
    });
    return;
  }
  // 서명: 시트에서 고르거나 그리면 그 서명을 놓을 준비를 한다.
  openSignSheet({
    openSheet,
    closeSheet,
    toast,
    defaultName: () => {
      const people = loadPeople(store);
      const pid = docPerson(store, currentDoc?.id ?? null);
      return (people.find((x) => x.id === pid) ?? people[0])?.fields.name ?? '';
    },
    onReady: (sign) => {
      setTool('sign');
      lastSign = sign;
      if (ext() === 'PDF') armPdfSign(sign); else { pendingSign = sign; toast(sign.desc === '도장' ? t("도장을 넣을 자리를 누르세요") : t("서명을 넣을 자리를 누르세요")); }
      void armSpots(sign);
    },
  });
});
// ── 전자 서명이 든 PDF ──────────────────────────────────────
// 다시 쓰면 서명이 더는 유효하지 않으므로, 처음 덮어쓰기 전에 고르게 한다. 승낙한 문서는 다시 묻지 않는다.
const signatureAccepted = new Set<string>();
async function breaksSignature(): Promise<boolean> {
  const st = pdfState();
  if (!st || !currentDoc || !pdfDirty() || signatureAccepted.has(currentDoc.id)) return false;
  return hasDigitalSignature(st.bytes);
}
function askSignedChoice(): Promise<'copy' | 'overwrite' | null> {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v: 'copy' | 'overwrite' | null) => {
      if (done) return;
      done = true;
      sheetCancel = null;
      scrimEl.removeEventListener('click', cancel);
      closeSheet();
      resolve(v);
    };
    const cancel = () => finish(null);
    sheetCancel = cancel;
    openSheet(
      `<h2>${t("전자 서명이 있는 PDF예요")}</h2>
       <p class="foot" style="margin-top:0">${t("그대로 저장하면 파일을 다시 쓰게 되어 전자 서명이 더는 유효하지 않아요. 사본으로 저장하면 원본의 서명은 그대로 남아요.")}</p>
       <button type="button" class="mi-save" data-act="copy">${t("사본으로 저장")}</button>
       <button type="button" class="mi-clear" data-act="overwrite">${t("그대로 저장")}</button>
       <button type="button" class="mi-clear" data-act="cancel">${t("취소")}</button>`,
      (root) => {
        root.querySelector('[data-act="copy"]')!.addEventListener('click', () => finish('copy'));
        root.querySelector('[data-act="overwrite"]')!.addEventListener('click', () => finish('overwrite'));
        root.querySelector('[data-act="cancel"]')!.addEventListener('click', cancel);
      },
    );
    scrimEl.addEventListener('click', cancel);
  });
}

/** 고치기를 마치고 저장한다. 사람이 그만두면 false(고치던 화면 그대로). */
let finishing: Promise<boolean> | null = null;
function finishEditing(): Promise<boolean> {
  return (finishing ??= saveAndLeaveEditing().finally(() => { finishing = null; }));
}
async function saveAndLeaveEditing(): Promise<boolean> {
  (document.activeElement as HTMLElement | null)?.blur(); // 열린 입력 칸을 먼저 넣는다.
  if (ext() === 'PDF') {
    let asCopy = false;
    if (await withProgress({ title: t("저장하는 중"), kind: 'PDF' }, breaksSignature)) {
      const choice = await askSignedChoice();
      if (!choice) return false;
      if (choice === 'copy') asCopy = true;
      else signatureAccepted.add(currentDoc!.id);
    }
    setEditing(false);
    const name = `${stripExt(docName)} (${t("사본")}).pdf`;
    const made: Awaited<ReturnType<typeof importBytes>>[] = [];
    try {
      const saved = await withProgress({ title: t("저장하는 중"), kind: 'PDF' }, () => (currentDoc
        ? finishPdfEdit(async (b) => { if (asCopy) made.push(await importBytes(name, b)); else await saveDoc(currentDoc!.id, b); })
        : false));
      if (saved && made.length) {
        // 화면은 고친 바이트를 보고 있으므로 사본으로 옮겨 간다(원본에 다시 쓰이지 않게).
        signatureAccepted.add(made[0].id);
        await moveImportedIntoFolder([made[0].id]);
        await openDoc(made[0]);
        toast(t("사본에 저장했어요. 원본은 그대로예요"));
      } else if (saved) toast(t("고친 내용을 저장했어요"));
    } catch (e) { toast(t("저장하지 못했어요")); console.error('S0 pdf save failed', e); }
    return true;
  }
  const changed = dirty || officeDirty();
  setEditing(false);
  if (changed) {
    try { await withProgress({ title: t("저장하는 중"), kind: ext() }, saveWorkingCopy); toast(t("고친 내용을 저장했어요")); noteSuccess('save'); } catch (e) { toast(t("저장하지 못했어요")); console.error('S0 save failed', e); }
    setStatus();
  }
  return true;
}
$('btn-done').addEventListener('click', () => void finishEditing());
// 되돌리기·다시 하기: 고치는 동안만 상단 바에 나타난다. 연 문서를 따라가 PDF는 pdf-edit의
// 메모리 되돌리기, HWP·HWPX는 엔진 스냅샷을 쓴다. 문서 상태가 바뀌면 commit 때와 같은 길로
// 다시 그린다(쪽수가 변하면 전체 배치, 아니면 그려진 쪽만 다시).
function applyHistory(fn: (d: HwpDocument) => boolean) {
  if (!doc || !editing) return;
  if (!fn(doc)) return;
  deselectSign(); // 되돌린 모습에서는 고른 서명의 주소를 보증하지 못한다
  if (doc.pageCount() !== views.length) layoutPages(); else redrawAll();
  find.refresh(); // 글자가 바뀌었으니 찾기 결과도 다시 얹는다.
  dirty = true;
  setStatus();
  refreshFillBanner(); // 되돌리면 채울 칸도 다시 센다(D3: 배너가 옛 칸 수를 가리키던 결함)
}
// 단추의 막힘 상태는 양쪽 되돌리기가 하나씩 알려 주고, 지금 연 문서 종류가 고른다.
function refreshUndoButtons() {
  const pdf = ext() === 'PDF';
  const office = officeIsOpen();
  $<HTMLButtonElement>('btn-undo').disabled = pdf ? !pdfCanUndo() : office ? !officeCanUndo() : !canUndo();
  $<HTMLButtonElement>('btn-redo').disabled = pdf ? !pdfCanRedo() : office ? !officeCanRedo() : !canRedo();
}
onUndoStateChange(refreshUndoButtons);
onOfficeUndoStateChange(refreshUndoButtons);
trackKeyboard(); // 키보드가 뜨면 칩 띠·시트를 그 위로 올리고 가린 입력 칸을 보이게 한다.
initSignFloat({
  getDoc: () => doc,
  getScale,
  refresh: () => { if (!doc) return; if (doc.pageCount() !== views.length) layoutPages(); else redrawAll(); },
  changed: () => { dirty = true; setStatus(); },
  toast,
});
onScaleChange(() => { if (hasSignSelection()) deselectSign(); }); // 확대·돌림 뒤 틀이 어긋나지 않게 고르기를 푼다
onPdfUndoStateChange(refreshUndoButtons);
$('btn-undo').addEventListener('click', () => {
  if (ext() === 'PDF') { if (editing) pdfUndo(); return; }
  if (officeIsOpen()) { if (editing) officeUndo(); return; }
  void withProgress({ title: t("되돌리는 중") }, () => applyHistory(undoEdit));
});
$('btn-redo').addEventListener('click', () => {
  if (ext() === 'PDF') { if (editing) pdfRedo(); return; }
  if (officeIsOpen()) { if (editing) officeRedo(); return; }
  void withProgress({ title: t("다시 하는 중") }, () => applyHistory(redoEdit));
});

$('btn-back').addEventListener('click', async () => {
  reader.close(false);
  if (editing) {
    // PDF는 서명 확인에서 그만둘 수 있어 끝날 때까지 기다린다. 그 밖은 저장을 두고 바로 나간다.
    if (ext() !== 'PDF') void finishEditing();
    else if (!(await finishEditing())) return;
  }
  enterFolder(null); // 폴더에서 연 문서라도 맨 위 홈으로 돌아간다(D6: folder-view 잔상이 currentRoot를 가리키던 결함)
  show('home');
});

// 바탕 저장(D-AND-6): 고치는 중에 앱이 뒤로 가면 작업 사본을 조용히 저장한다.
// 뒤로 가기와 같은 저장 길(완료 단추와 같은 함수)이며, 바뀐 것이 없으면 저장하지 않는다.
// visibilitychange·pagehide는 iOS·Android 둘 다 뒤로 갈 때 온다. 편집 모드는 그대로 둔다.
let autosaving = false;
function editingDirty(): boolean {
  if (ext() === 'PDF') return pdfEditing() && pdfDirty();
  if (officeIsOpen()) return officeDirty();
  return dirty;
}
async function autosaveOnHide(): Promise<void> {
  if (autosaving || current !== 'viewer' || !editing || !currentDoc) return;
  (document.activeElement as HTMLElement | null)?.blur?.(); // 열린 입력 칸을 먼저 넣는다(완료 단추와 같다)
  if (!editingDirty()) return;
  autosaving = true;
  try {
    // 전자 서명이 깨지는 저장은 묻지 않고 하지 않는다(고친 내용은 화면에 남는다).
    if (ext() === 'PDF' && (await breaksSignature())) return;
    // 바탕에서는 다리 응답이 안 올 수 있어 저장이 영영 안 끝나면 다음 저장이 막힌다.
    // 일정 시간이 지나면 그만 기다린다(이미 끝난 저장은 그대로 둔다 — 멱등).
    // PDF는 편집 상태를 유지한 채 굽는 스냅샷을 쓴다(finishPdfEdit는 teardown으로 고치기를 걷는다).
    const save = ext() === 'PDF' ? savePdfEditSnapshot((b) => saveDoc(currentDoc!.id, b)) : saveWorkingCopy();
    await Promise.race([save, new Promise((_, rej) => setTimeout(() => rej(new Error('autosave timeout')), 10000))]);
    setStatus();
  } catch (e) {
    console.error('S0 autosave failed', e);
    // 저장에 실패해 고치기 상태가 걷혔으면(다시 열기 실패 등) 화면도 편집 종료로 맞춘다.
    if (ext() === 'PDF' && !pdfEditing()) setEditing(false);
  }
  finally { autosaving = false; }
}
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'hidden') void autosaveOnHide();
});
window.addEventListener('pagehide', () => { void autosaveOnHide(); });

// ── 시트 ────────────────────────────────────────────────────
// VoiceOver(Q5): 열면 머리글로 초점을 옮기고, Tab이 시트 안만 돌게 막으며, 닫면 열었던 단추로 돌려준다.
// 겹쳐 열 때는 처음 열었던 곳을 기억한다(시트를 갈아 끼우는 동안에는 덮어 쓰지 않는다).
let sheetReturnFocus: HTMLElement | null = null;
const SHEET_FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
function openSheet(html: string, wire: (root: HTMLElement) => void) {
  sheetEl.innerHTML = '<div class="grab"></div>' + html;
  // 아래 단추가 늘 보이는 시트(.sheet-foot): 몸통만 스크롤하고 단추는 시트 바닥에 둔다.
  sheetEl.classList.toggle('pinned', !!sheetEl.querySelector(':scope > .sheet-foot'));
  wire(sheetEl);
  if (sheetEl.hidden && document.activeElement instanceof HTMLElement) sheetReturnFocus = document.activeElement;
  sheetEl.hidden = false;
  scrimEl.hidden = false;
  const head = sheetEl.querySelector<HTMLElement>('h2');
  if (head) {
    head.setAttribute('tabindex', '-1');
    head.focus();
  }
}
// 약속(Promise)을 쥔 확인 시트(암호·개인정보·스캔 동의)의 취소 길. Android 뒤로 가기는 시트를 그냥 닫으면
// 약속이 영영 안 풀리므로, 뒤로 가기는 이 취소를 먼저 부른다.
let sheetCancel: (() => void) | null = null;
const closeSheetByBack = () => { const c = sheetCancel; if (c) c(); else closeSheet(); };
function closeSheet() {
  sheetEl.hidden = true;
  sheetEl.classList.remove('pinned');
  scrimEl.hidden = true;
  sheetReturnFocus?.focus();
  sheetReturnFocus = null;
}
// 시트 안에서 Tab은 안의 칸들만 돌게 한다. 머리글에서 위로는 마지막 칸으로, 마지막 칸에서 아래로는 머리글 다음 첫 칸으로 되감는다.
sheetEl.addEventListener('keydown', (e) => {
  if (e.key !== 'Tab' || sheetEl.hidden) return;
  const els = [...sheetEl.querySelectorAll<HTMLElement>(SHEET_FOCUSABLE)].filter((el) => el.getClientRects().length > 0);
  if (!els.length) return;
  const first = els[0];
  const last = els[els.length - 1];
  const at = document.activeElement;
  const inside = at instanceof HTMLElement && sheetEl.contains(at);
  const head = sheetEl.querySelector<HTMLElement>('h2[tabindex="-1"]');
  if (e.shiftKey && (!inside || at === first || at === head)) { e.preventDefault(); last.focus(); }
  else if (!e.shiftKey && (!inside || at === last)) { e.preventDefault(); first.focus(); }
});

const escapeHtml = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

// 암호가 걸린 PDF의 암호를 묻는다. 시트를 닫거나 취소하면 null.
function askPassword(name: string, wrong: boolean): Promise<string | null> {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v: string | null) => {
      if (done) return;
      done = true;
      sheetCancel = null;
      scrimEl.removeEventListener('click', cancel);
      closeSheet();
      resolve(v);
    };
    const cancel = () => finish(null);
    sheetCancel = cancel;
    openSheet(
      `<h2>${t("암호가 걸린 문서예요")}</h2>
       <p class="foot" style="margin-top:0">${t("‘{name}’를 열려면 암호를 넣어 주세요.", { name: escapeHtml(name) })}</p>
       <div class="group"><div class="box mi-field">
         <label for="pdf-pw">${t("암호")}</label>
         <input id="pdf-pw" type="password" autocomplete="off" autocapitalize="off" spellcheck="false" />
       </div></div>
       ${wrong ? `<p class="foot pw-wrong">${t("암호가 맞지 않아요. 다시 넣어 주세요.")}</p>` : ''}
       <button type="button" class="mi-save" data-act="open">${t("열기")}</button>
       <button type="button" class="mi-clear" data-act="cancel">${t("취소")}</button>`,
      (root) => {
        const input = root.querySelector<HTMLInputElement>('#pdf-pw')!;
        const submit = () => { if (input.value) finish(input.value); else input.focus(); };
        root.querySelector('[data-act="open"]')!.addEventListener('click', submit);
        root.querySelector('[data-act="cancel"]')!.addEventListener('click', cancel);
        input.addEventListener('keydown', (e) => { if (e.key === 'Enter') submit(); });
        setTimeout(() => input.focus(), 50);
      },
    );
    scrimEl.addEventListener('click', cancel);
  });
}
scrimEl.addEventListener('click', () => { closeSheet(); if (editing) refreshFillBanner(); });

// 공유 시트의 인쇄·보내기 몸통. 시트 단추와 홈 목록의 꾹 누른 메뉴(인쇄·보내기)가 같이 쓴다.
async function printCurrent(): Promise<void> {
  try {
    if (!currentDoc) throw new Error('문서가 없어요');
    if (ext() === 'PDF') {
      const path = await withProgress({ title: t("인쇄 준비 중"), kind: 'PDF' }, () => shareCopy(currentDoc!.id));
      if (!(await printPdfFile(path, docName, $('btn-share').getBoundingClientRect()))) toast(t("이 기기에서는 인쇄를 쓸 수 없어요"));
    } else if (officeIsOpen()) {
      await printOffice(docName, $('btn-share').getBoundingClientRect());
    } else if (doc) {
      await printHwp(doc, docName, $('btn-share').getBoundingClientRect());
    }
  } catch (e) { toast(t("인쇄하지 못했어요")); console.error('S0 print failed', e); }
}

// 보낼 PDF 한 끗 만들기: 보내기 전 점검·가리기·잠금 풀기까지 해 두고 공유는 하지 않는다.
// PDF로 보내기와 AI에게 넘기기 "파일로"가 같은 끗을 쓰고, 다음 태스크는 이 PDF를 API 부름에 붙인다.
// 공유에 쓸 파일 경로와 이름을 돌려준다. 그만두기·실패는 null — 이유는 이미 알림으로 말했다.
// 붙인 사본은 만들기에 끼지 않는다 — 보내는 쪽에서 덧붙인다.
async function buildSendPdf(base = stripExt(docName), anchor?: DOMRect): Promise<{ path: string; name: string } | null> {
  const sendAnchor = anchor ?? $('btn-share').getBoundingClientRect();
  const pdfName = `${base}.pdf`;
  const kind = ext();
  try {
    if (kind === 'PDF' && currentDoc) {
      // PDF 문서: 작업 사본을 그대로, 암호 문서는 푼 평문으로(다시 잠그지 않는다). 암호는 어디에도 적지 않는다.
      const id = currentDoc.id;
      const bytes = await withProgress({ title: t("보내기 전 점검 중"), kind: 'PDF' }, async () => {
        if (dirty) await saveWorkingCopy();
        return new Uint8Array(await readDoc(id));
      });
      const pw = pdfPassword();
      const chk = await checkPdf(bytes, pw);
      let send: Uint8Array;
      try {
        if (chk.findings.length > 0) {
          const choice = await askPiiChoice(summaryLine(summarize(chk.findings)), t("가린 쪽은 그림으로 바뀌어 글자를 고르거나 찾을 수 없어요."), chk.findings[0]?.text);
          if (!choice) return null;
          send = await withProgress({ title: choice === 'mask' ? t("개인정보 가리는 중") : t("보낼 준비 중"), kind: 'PDF' }, async () => {
            const out = choice === 'mask' ? await chk.masked() : bytes;
            // AI 앱이 열어 볼 수 있어야 하므로 잠그지 않은 채로 보낸다.
            return pw !== undefined ? await unlockPdf(out, pw) : out;
          });
        } else {
          send = pw !== undefined ? await withProgress({ title: t("보낼 준비 중"), kind: 'PDF' }, () => unlockPdf(bytes, pw)) : bytes;
        }
      } finally { chk.close(); }
      return { path: await shareBytes(pdfName, send), name: pdfName };
    }
    // HWP·HWPX·오피스: 쪽 크기 벡터 PDF로 만든다. withPdfBuild가 공유를 막고, 만든 경로를 받아 둔다.
    let masked: HwpDocument | null = null; // HWP: 가린 사본을 따로 열어 그것을 PDF로 만든다
    try {
      // 보내기 전 점검: 원래 형식 보내기와 같은 시트. 작업 사본·화면은 바꾸지 않는다.
      let maskOffice = false;
      if (officeIsOpen() && isOffice(kind) && currentDoc) {
        const id = currentDoc.id;
        // 구형(DOC·XLS·PPT)은 파일 안을 읽어 찾을 수 없어, PDF로 나갈 화면 글자를 훑는다.
        const sum = await withProgress({ title: t("보내기 전 점검 중"), kind }, async () => {
          if (isLegacy(kind)) return findInPages(await officePrintPages());
          if (officeDirty()) await saveWorkingCopy();
          return findInOffice(new Uint8Array(await readDoc(id)), kind);
        });
        if (sum.total > 0) {
          const canMask = kind !== 'PPTX'; // 슬라이드는 그림으로 그려 PDF로 만들므로 가릴 수 없다
          const choice = await askPiiChoice(summaryLine(sum), canMask ? '' : t("슬라이드를 PDF로 보낼 때는 가릴 수 없어요. 원래 형식으로 보내면 가릴 수 있어요."), sum.findings[0]?.text, canMask);
          if (!choice) return null;
          maskOffice = choice === 'mask';
        }
      } else if (doc && (kind === 'HWP' || kind === 'HWPX')) {
        const sum = await withProgress({ title: t("보내기 전 점검 중"), kind }, async () => findInHwp(doc!));
        if (sum.total > 0) {
          const choice = await askPiiChoice(summaryLine(sum), '', sum.findings[0]?.text);
          if (!choice) return null;
          if (choice === 'mask') {
            const b = maskedHwpBytes(kind === 'HWPX' ? doc.exportHwpx() : doc.exportHwp(), kind, HwpDocument);
            if (!b) { toast(t("일부를 가리지 못했어요. 보내지 않았어요")); return null; }
            masked = new HwpDocument(b);
          }
        }
      }
      let path: string | null = null;
      const held = (p: string) => { path = p; return Promise.resolve(p); }; // 만든 PDF를 받아 둔다(공유는 하지 않는다)
      const ok = await withPdfBuild(() =>
        officeIsOpen() ? withPdfPost(held, () => printOffice(pdfName, sendAnchor, 'pdf', maskOffice ? maskPrintPages : undefined))
          : doc ? withPdfPost(held, () => printHwp(masked ?? doc!, pdfName, sendAnchor, 'pdf'))
            : Promise.resolve(false));
      if (!ok) { toast(t("이 기기에서는 PDF로 보낼 수 없어요")); return null; }
      if (!path) return null; // 그만두기: 만들기가 끝나지 않았다
      return { path, name: pdfName };
    } finally { masked?.free(); }
  } catch (e) { toast(t("PDF를 만들지 못했어요")); console.error('S0 pdf build failed', e); return null; }
}

// PDF로 보내기: 지금 화면의 문서(고친 것 포함)를 쪽 크기 벡터 PDF로 만들어 OS 공유 화면으로 보낸다.
// 만들기는 buildSendPdf 한 끗. 공유를 띄웠으면 true.
async function sendAsPdf(base = stripExt(docName), anchor?: DOMRect): Promise<boolean> {
  const sendAnchor = anchor ?? $('btn-share').getBoundingClientRect();
  const built = await buildSendPdf(base, anchor);
  if (!built) return false;
  try {
    // 붙인 사본이 있으면 쪽을 덧붙인 파일을 보낸다. AI에게 넘기기 "파일로" 길에서는 붙이지 않는다.
    const path = attachedNow().length ? await mergeAttachments(built.path, built.name) : built.path;
    if (!path) { toast(t("PDF를 만들지 못했어요")); return false; }
    if (await shareFile(path, built.name, sendAnchor)) { noteSuccess('send'); return true; }
    toast(t("이 기기에서는 보내기를 쓸 수 없어요"));
    return false;
  } catch (e) { toast(t("PDF를 만들지 못했어요")); console.error('S0 pdf send failed', e); return false; }
}

// AI에게 넘기기 "파일로": 문서 전체를 PDF 파일로 OS 공유 화면에 보낸다. 만들기는 buildSendPdf 한 끗이고,
// 붙인 사본은 붙이지 않는다. 파일 이름은 <문서 이름>.pdf다. 공유를 띄웠으면 true — 시트를 닫는다.
async function sendHandoffFile(anchor: DOMRect): Promise<boolean> {
  const built = await buildSendPdf(stripExt(docName), anchor);
  if (!built) return false;
  try {
    if (await shareFile(built.path, built.name, anchor)) { noteSuccess('send'); return true; }
    toast(t("이 기기에서는 보내기를 쓸 수 없어요"));
    return false;
  } catch (e) { toast(t("PDF를 만들지 못했어요")); console.error('S0 handoff pdf failed', e); return false; }
}

// 보내기 전 점검: 번호가 있으면 묻는다. 'mask' 뒷자리 가리고 보내기(기본) · 'plain' 그대로 · null 취소.
// preview가 있으면 [미리 보기]: 보내기를 멈추고 찾기 막대로 첫 번호 자리를 보여 준다.
// canMask가 false면 가리기 단추 없이 그대로 보내기·취소만(가릴 수 없는 경로).
function askPiiChoice(line: string, note = '', preview?: string, canMask = true): Promise<'mask' | 'plain' | null> {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v: 'mask' | 'plain' | null) => {
      if (done) return;
      done = true;
      sheetCancel = null;
      scrimEl.removeEventListener('click', cancel);
      closeSheet();
      resolve(v);
    };
    const cancel = () => finish(null);
    sheetCancel = cancel;
    openSheet(
      `<h2>${t("개인정보가 있어요")}</h2>
       <p class="foot" style="margin-top:0">${escapeHtml(line)}.${canMask ? ' ' + t("뒷자리를 가리고 보낼 수 있어요. 지금 고치는 문서는 바뀌지 않아요.") : ''}${note ? ' ' + escapeHtml(note) : ''}</p>
       ${canMask ? `<button type="button" class="mi-save" data-act="mask">${t("뒷자리 가리고 보내기")}</button>` : ''}
       ${preview ? `<button type="button" class="mi-clear" data-act="preview">${t("미리 보기")}</button>` : ''}
       <button type="button" class="mi-clear" data-act="plain">${t("그대로 보내기")}</button>
       <button type="button" class="mi-clear" data-act="cancel">${t("취소")}</button>`,
      (root) => {
        root.querySelector('[data-act="preview"]')?.addEventListener('click', () => { finish(null); find.open(preview); });
        root.querySelector('[data-act="mask"]')?.addEventListener('click', () => finish('mask'));
        root.querySelector('[data-act="plain"]')!.addEventListener('click', () => finish('plain'));
        root.querySelector('[data-act="cancel"]')!.addEventListener('click', cancel);
      },
    );
    scrimEl.addEventListener('click', cancel);
  });
}

// HWP↔HWPX로 바꾼 바이트. 새 형식에 담지 못하는 요소가 있으면 먼저 알리고, 그만두면 null.
async function convertHwp(target: 'HWP' | 'HWPX'): Promise<Uint8Array | null> {
  const { bytes, lost } = await withProgress({ title: t("보낼 준비 중"), kind: ext() }, async () => {
    const out = target === 'HWPX' ? doc!.exportHwpxWithReport() : doc!.exportHwpWithReport();
    const report = JSON.parse(out.contentLoss()) as { count?: number };
    return { bytes: out.takeBytes(), lost: report.count ?? 0 };
  });
  return lost === 0 || (await askLoss(target, lost)) ? bytes : null;
}

function askLoss(target: string, n: number): Promise<boolean> {
  return new Promise((resolve) => {
    let done = false;
    const finish = (v: boolean) => {
      if (done) return;
      done = true;
      sheetCancel = null;
      scrimEl.removeEventListener('click', cancel);
      closeSheet();
      resolve(v);
    };
    const cancel = () => finish(false);
    sheetCancel = cancel;
    openSheet(
      `<h2>${t("빠지는 것이 있어요")}</h2>
       <p class="foot" style="margin-top:0">${t("{ex} 형식에 담지 못하는 요소 {n}개가 빠져요. 지금 문서는 바뀌지 않아요.", { ex: target, n })}</p>
       <button type="button" class="mi-save" data-act="go">${t("계속 보내기")}</button>
       <button type="button" class="mi-clear" data-act="cancel">${t("취소")}</button>`,
      (root) => {
        root.querySelector('[data-act="go"]')!.addEventListener('click', () => finish(true));
        root.querySelector('[data-act="cancel"]')!.addEventListener('click', cancel);
      },
    );
    scrimEl.addEventListener('click', cancel);
  });
}

async function sendCurrent(base?: string, target?: 'HWP' | 'HWPX'): Promise<void> {
  try {
    if (!currentDoc) throw new Error('문서가 없어요');
    const id = currentDoc.id;
    const ending = target?.toLowerCase() ?? docName.split('.').pop();
    const sendName = base || target ? `${base ?? stripExt(docName)}.${ending}` : undefined;
    // 보내기 전 점검(HWP·HWPX·Office·PDF): 번호가 없으면 시트 없이 그대로 보낸다.
    let maskedPath: string | null = null;
    const kind = ext();
    if (doc && (kind === 'HWP' || kind === 'HWPX')) {
      const sum = await withProgress({ title: t("보내기 전 점검 중"), kind }, async () => findInHwp(doc!));
      if (sum.total > 0) {
        const choice = await askPiiChoice(summaryLine(sum), '', sum.findings[0]?.text);
        if (!choice) return;
        if (choice === 'mask') {
          const converted = target ? await convertHwp(target) : null;
          if (target && !converted) return;
          maskedPath = await withProgress({ title: t("개인정보 가리는 중"), kind }, async () => {
            const bytes = converted ?? (kind === 'HWPX' ? doc!.exportHwpx() : doc!.exportHwp());
            const masked = maskedHwpBytes(bytes, target ?? kind, HwpDocument);
            return masked ? shareBytes(sendName ?? docName, masked) : null;
          });
          if (!maskedPath) { toast(t("일부를 가리지 못했어요. 보내지 않았어요")); return; }
        }
      }
    }
    if (isLegacy(kind)) {
      // 구형 형식: 파일 안의 번호는 가릴 수 없다(읽기만 한다). 화면 글자에서 찾아 알리고, 가리려면 PDF로 보내게 안내한다.
      const sum = officeIsOpen() ? await withProgress({ title: t("보내기 전 점검 중"), kind }, async () => findInPages(await officePrintPages())) : null;
      if (sum && sum.total > 0) {
        const choice = await askPiiChoice(summaryLine(sum), t("구형 형식 파일은 번호를 가릴 수 없어요. PDF로 보내면 가릴 수 있어요."), sum.findings[0]?.text, false);
        if (choice !== 'plain') return;
      }
    } else if (isOffice(kind) && officeIsOpen()) {
      // Office: 고친 것을 먼저 작업 사본에 쓰고, 그 바이트에서 찾는다(화면 엔진과 무관하게 ZIP을 직접 읽는다).
      const bytes = await withProgress({ title: t("보내기 전 점검 중"), kind }, async () => {
        if (officeDirty()) await saveWorkingCopy();
        return new Uint8Array(await readDoc(id));
      });
      const sum = findInOffice(bytes, kind);
      if (sum.total > 0) {
        const choice = await askPiiChoice(summaryLine(sum), '', sum.findings[0]?.text);
        if (!choice) return;
        if (choice === 'mask') {
          maskedPath = await withProgress({ title: t("개인정보 가리는 중"), kind }, async () => {
            const masked = maskedOfficeBytes(bytes, kind);
            return masked ? shareBytes(sendName ?? docName, masked) : null;
          });
          if (!maskedPath) { toast(t("일부를 가리지 못했어요. 보내지 않았어요")); return; }
        }
      }
    }
    if (kind === 'PDF') {
      const bytes = new Uint8Array(await readDoc(id));
      const chk = await withProgress({ title: t("보내기 전 점검 중"), kind }, () => checkPdf(bytes, pdfPassword()));
      try {
        if (chk.findings.length > 0) {
          const choice = await askPiiChoice(summaryLine(summarize(chk.findings)), t("가린 쪽은 그림으로 바뀌어 글자를 고르거나 찾을 수 없어요."), chk.findings[0]?.text);
          if (!choice) return;
          if (choice === 'mask') {
            maskedPath = await withProgress({ title: t("개인정보 가리는 중"), kind }, async () => shareBytes(sendName ?? docName, await chk.masked()));
          }
        }
      } finally { chk.close(); }
    }
    if (target && !maskedPath) {
      const converted = await convertHwp(target);
      if (!converted) return;
      maskedPath = await shareBytes(sendName!, converted);
    }
    // 고친 것이 없으면 작업 사본을 다시 쓰지 않는다. 가린 사본은 작업 사본과 따로라 저장하지 않는다.
    let path = maskedPath ?? await withProgress({ title: t("보낼 준비 중"), kind: ext() }, async () => { if (dirty || officeDirty()) await saveWorkingCopy(); return shareCopy(id, sendName); });
    // PDF 문서에 붙인 사본: 보낼 PDF 뒤에 이미지 쪽을 덧붙인다. 작업 사본은 바꾸지 않는다.
    if (kind === 'PDF' && attachedNow().length) {
      const merged = await mergeAttachments(path, sendName ?? docName);
      if (!merged) { toast(t("사본을 붙이지 못했어요. 보내지 않았어요")); return; }
      path = merged;
    }
    // OS 공유 화면(카카오톡·메일 등)을 띄운다.
    if (await shareFile(path, target ? sendName! : docName, $('btn-share').getBoundingClientRect())) noteSuccess('send'); else toast(t("이 기기에서는 보내기를 쓸 수 없어요"));
  } catch (e) { toast(t("저장하지 못했어요")); mark(`send_failed ${(e as Error | null)?.name ?? ''}: ${String((e as Error | null)?.message ?? e).slice(0, 160)}`); }
  setStatus();
}

// 보낼 이름: 고친 문서면 군더더기를 걷고 내 이름을 붙여 제안한다. 확장자는 고른 형식이 정한다.
const stripExt = (n: string) => n.replace(/\.[^.]+$/, '');
const cleanBase = (v: string) => v.replace(/[\\/:*?"<>|\u0000-\u001f]/g, '_').trim().replace(/\.+$/, '');

// 붙인 사본: 문서별로 가린 JPEG들을 들고 있다가 PDF 뒤에 쪽으로 붙인다. 문서가 바뀌면 비운다.
let attached: { docId: string; jpegs: Uint8Array[] } = { docId: '', jpegs: [] };
const attachedNow = (): Uint8Array[] => (currentDoc && attached.docId === currentDoc.id ? attached.jpegs : []);

/** 보낼 PDF(out/ 안의 파일) 뒤에 붙인 사본 쪽을 덧붙여 새 파일로 쓰고 그 경로를 돌려준다. */
async function mergeAttachments(pdfPath: string, outName: string): Promise<string | null> {
  const jpegs = attachedNow();
  const bytes = new Uint8Array(await outRead(pdfPath)); // shareBytes가 out/을 비우므로 먼저 읽는다
  const merged = await withProgress({ title: t("사본을 붙이는 중"), kind: 'PDF' }, () => appendImagePages(bytes, jpegs, pdfPassword()));
  return shareBytes(outName.replace(/\.[^.]+$/, '') + '.pdf', merged);
}

async function openShareSheet(keepBase?: string): Promise<void> {
  const edited = dirty || officeDirty() || (currentDoc ? await docEdited(currentDoc.id) : false);
  const base0 = keepBase ?? stripExt(suggestSendName(docName, { edited, person: myName() }));
  const n = attachedNow().length;
  const model = sendSheetModel(ext(), n, isTextOnly(ext()));
  let picked: SendFormat = model.first; // 매번 "받은 그대로"가 기본이다
  openSheet(sendSheetHtml(model, base0), (root) => {
    const input = root.querySelector<HTMLInputElement>('#send-name')!;
    const base = () => cleanBase(input.value) || stripExt(docName);
    const send = async (fmt: SendFormat) => { const b = base(); closeSheet(); if (fmt === 'pdf') await sendAsPdf(b); else await sendCurrent(b, fmt === 'other' ? otherHwp(ext()) ?? undefined : undefined); };
    // 형식 줄: 누르면(또는 화살표 키) 고르기만 한다. 줄 끝의 보내기는 그 형식을 한 번에 보낸다.
    const pick = (fmt: SendFormat) => {
      if (!model.formats.some((f) => f.fmt === fmt)) return;
      picked = fmt;
      for (const row of root.querySelectorAll<HTMLElement>('.row.fmt')) {
        const on = row.dataset.fmt === fmt;
        row.setAttribute('aria-checked', String(on));
        row.tabIndex = on ? 0 : -1;
        if (on) row.focus();
      }
    };
    root.querySelectorAll<HTMLElement>('.row.fmt').forEach((row) => {
      row.addEventListener('click', (e) => { if (!(e.target as Element).closest('.send-now')) pick(row.dataset.fmt as SendFormat); });
      row.addEventListener('keydown', (e) => {
        const fmt = stepSendFormat(model, row.dataset.fmt as SendFormat, e.key);
        if (fmt) { e.preventDefault(); pick(fmt); }
      });
    });
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') input.blur(); });
    root.querySelector('[data-act="send"]')?.addEventListener('click', () => { void send(picked); });
    root.querySelectorAll<HTMLElement>('[data-send]').forEach((b) => b.addEventListener('click', () => { void send(b.dataset.send as SendFormat); }));
    root.querySelector('[data-act="print"]')?.addEventListener('click', async () => { closeSheet(); await printCurrent(); });
    root.querySelector('[data-act="unattach"]')?.addEventListener('click', () => { attached = { docId: '', jpegs: [] }; void openShareSheet(base()); });
    root.querySelector('[data-act="attach"]')?.addEventListener('click', () => {
      const b = base();
      if (!currentDoc) return;
      const docId = currentDoc.id;
      openAttachSheet({
        openSheet,
        closeSheet,
        toast,
        onChange: (jpegs) => { attached = { docId, jpegs }; },
        onClose: () => { void openShareSheet(b); },
      }, attachedNow());
    });
  });
}
$('btn-share').addEventListener('click', () => { void openShareSheet(); });

// 찾기·바꾸기: 문서 상태는 find.ts가 갖고, 이쪽에서는 살아 있는 값만 getter로 넘긴다.
const find = setupFind({
  getDoc: () => doc,
  getViews: () => (officeIsOpen() ? officeViews() : ext() === 'PDF' ? (pdfState()?.pageEls ?? []).map((el) => ({ el })) : views),
  getScale,
  getPagesEl: () => pagesEl,
  toast,
  // 바꾸기는 고치기 모드에서만. PDF는 없고, Office는 형식 모듈이 고치기를 줄 때만.
  canReplace: () => editing && ext() !== 'PDF' && (!officeIsOpen() || officeCanEdit()),
  replaceOther: () => (officeIsOpen() && officeCanEdit() ? { one: officeReplaceOne, all: officeReplaceAll } : null),
  // Office 문서는 형식 모듈이 찾고(office.ts), 다른 시트에 있는 히트는 그 시트로 옮긴다.
  // PDF는 PDF.js 글자 조각에서 찾는다(pdf-find.ts, 첫 찾기 때 쪽 글자를 읽어 둔다).
  // 여는 동안에는 pdf가 잠깐 비어 있다. 이때 null을 돌려주면 find.ts가 빈 결과("없음")로
  // 굳히므로, 준비될 때까지 기다리는 찾기를 돌려준다(D1).
  search: () => {
    if (officeIsOpen()) return officeSearch;
    if (ext() !== 'PDF') return null;
    const st = pdfState();
    if (st) return (q: string) => searchPdf(st.pdf, q);
    return (q: string) => searchPdfWhenReady(
      () => (ext() === 'PDF' && !officeIsOpen() ? pdfState()?.pdf ?? null : null), q);
  },
  reveal: officeReveal,
  // 바꾼 뒤 본문 넣기와 같은 절차: 쪽수가 변했으면 다시 조판, 아니면 다시 그리고
  // 바뀜을 표시하고 상태를 고친 뒤 토스트로 알린다.
  commitReplace: (n) => {
    if (!doc && !officeIsOpen()) return;
    if (doc) {
      if (doc.pageCount() !== views.length) layoutPages(); else redrawAll();
      dirty = true;
      setStatus();
    }
    toast(n > 0 ? t("{n}곳을 바꿨어요", { n }) : t("바꾼 곳이 없어요"));
  },
});

// ── 머리글 읽기 단추 ──────────────────────────────────────────
// 브라우저 주소창의 읽기 아이콘처럼 파일 이름 옆에 둔다. 들어갈 때·나갈 때 모두 이 단추 하나다.
// 읽을 수 있는 문서에서만 보이고(아래 readable()), 읽기 화면에서는 눌린 채로 보인다.
function syncReaderBtn(): void {
  const b = $<HTMLButtonElement>('btn-reader');
  const open = reader.isOpen();
  b.hidden = !currentDoc || editing || !readable();
  b.setAttribute('aria-pressed', String(open));
  b.setAttribute('aria-label', open ? t("쪽 보기로") : t("읽기 모드"));
}

// ── 아래 캡슐 맞추기 ──────────────────────────────────────────
// 좁은 폰에서 캡슐(고치기·공유·더보기)이 삐져나가지 않게: 들어가지 않는 단추는
// 더보기 시트 맨 위로 옮긴다(고치기 > 공유 순). 더보기는 항상 남는다.
// 화면이 바뀔 때마다(크기·방향·글꼴·읽기 화면 여닫힘) 다시 잰다. 언어 바꾸기는 다시 불러오므로 열린 뒤 잰다.
let capOverflow: string[] = [];
/** 이 맞춤이 숨긴 단추들. 앱 로직이 숨긴 단추(읽기 전용 형식의 고치기 등)는 건드리지 않는다. */
let capManagedHidden = new Set<string>();
function layoutCapsule(): void {
  const cap = $<HTMLElement>('capsule');
  if (cap.hidden || cap.clientWidth === 0) return; // 고치는 중·읽는 중에는 캡슐이 없다
  const btns = [...cap.querySelectorAll<HTMLButtonElement>('.cap')];
  if (!btns.length) return;
  for (const b of btns) if (capManagedHidden.has(b.id)) b.hidden = false; // 지난번에 이 맞춤이 숨긴 것만 되돌린다
  capManagedHidden = new Set();
  const avail = btns.filter((b) => !b.hidden); // 앱이 숨긴 단추는 잴 것도 옮길 것도 없다
  if (!avail.length) { capOverflow = []; return; }
  // 다 들어가면 그대로 둔다(소수점 반올림으로 멀쩡한 캡슐을 건드리지 않는다)
  if (cap.scrollWidth <= cap.clientWidth + 1) { capOverflow = []; return; }
  const items = avail.map((b) => ({
    id: b.id,
    width: b.getBoundingClientRect().width,
    rank: b.id === 'btn-edit' ? 0 : 1,
    pinned: b.id === 'btn-more',
  }));
  const { visible, overflow } = fitCapsule(items, cap.clientWidth);
  const vis = new Set(visible);
  for (const b of avail) b.hidden = !vis.has(b.id);
  capManagedHidden = new Set(overflow);
  capOverflow = overflow;
}
window.addEventListener('resize', () => layoutCapsule());
window.addEventListener('orientationchange', () => requestAnimationFrame(() => layoutCapsule()));
document.fonts?.ready.then(() => layoutCapsule()).catch(() => {});

// ── AI 요약 옆 패널 ─────────────────────────────────────
// 저장된 요약이 있으면 묻지 않고 옆 패널에 바로 두고, 없으면 확인 시트(보낸 글 === 보인 글)를
// 거쳐 묻고 기기에 기억한다. "다시 요약"은 확인 시트부터 다시 묻고 갈아 끼운다.
async function summarizeCurrentDoc(force = false): Promise<void> {
  if (!currentDoc) return;
  const id = currentDoc.id;
  if (!force) {
    const saved = getSummary(id);
    if (saved) {
      sumPanel.show({ text: saved.text, savedAt: saved.savedAt, provider: saved.provider, model: saved.model });
      return;
    }
  }
  const text = await withProgress({ title: t("AI에게 넘길 글 준비 중"), kind: ext() }, () => aiDocText());
  if (text == null || !text.trim()) {
    toast(t("이 문서에서는 글자를 읽지 못했어요"));
    return;
  }
  const cfg = await aiConfig();
  if (!cfg) return; // 여는 사이에 끊겼으면 조용히 돌아간다
  // 요약은 넘기기보다 넓게 보내고(AI_SUMMARY_LIMIT), 분량·답 상한은 원문 길이를 따른다.
  const send = buildAiSendText(null, text, AI_SUMMARY_LIMIT);
  const plan = aiSummaryPlan(text.length);
  // 다시 묻기(force)인데 저장된 요약이 있으면 맨 위에 바뀐다는 한 줄을 붙인다. 그만두면 저장된 요약 그대로다.
  const prev = force ? getSummary(id) : null;
  await openAiConfirmSheet({ openSheet, closeSheet, toast, buildPdf: () => buildSendPdf(stripExt(docName)) }, {
    title: t("AI로 요약하기"),
    sendLabel: t("요약하기"),
    waitTitle: t("AI가 요약하는 중"),
    providerLabel: aiProviderName(cfg.provider),
    notice: prev ? t("이미 {date}에 요약했어요. 새로 요약하면 지금 요약을 바꿔요", { date: new Date(prev.savedAt).toLocaleString(intlLocale()) }) : undefined,
    count: send.count,
    text: send.text,
    system: aiSummarySystem(getLocale(), text.length),
    maxTokens: plan.maxTokens,
    // "파일로": 문서 전체를 PDF로 만들어 첨부로 보낸다. 글 대신 지시 한 줄만 가고,
    // 첨부에 문서 전체가 담긴다. 만들기는 buildSendPdf 한 끗(점검·가림·암호 풀기 포함).
    fileText: t("붙인 문서를 요약해 주세요"),
    resultTitle: t("AI 요약"),
    onResult: (answer) => {
      const at = Date.now();
      saveSummary(id, { text: answer, provider: cfg.provider, model: cfg.model, savedAt: at });
      sumPanel.show({ text: answer, savedAt: at, provider: cfg.provider, model: cfg.model });
    },
  });
}

const sumPanel: SummaryPanel = setupSummaryPanel({
  onResummarize: () => { void summarizeCurrentDoc(true); },
  onStart: () => { void summarizeCurrentDoc(); },
  docName: () => currentDoc?.name ?? '',
  toast,
});

// HWP·HWPX·DOCX·PDF(베타)를 폰 폭에 맞게 흘려 보여 주는 읽기 전용 화면(reader.ts). 문서를 바꾸지 않는다.
const readable = () => {
  const k = ext();
  if (k === 'PDF') return !!pdfState();
  if (officeIsOpen()) return officeCanRead();
  return !!doc && (k === 'HWP' || k === 'HWPX');
};
setupCalmView();
const reader = setupReader({
  // 지금 열린 문서의 읽기 소스. 못 읽는 문서는 안내하고 null.
  openSource: async (makeUrl) => {
    const k = ext();
    if (k === 'PDF') {
      return withProgress({ title: t("읽기 화면을 준비하는 중"), kind: 'PDF' }, async () => {
        const st = pdfState();
        if (!st) return null;
        if (await isImageOnly(st.pdf)) { toast(t("이 PDF는 그림이라 글자를 읽을 수 없어요")); return null; }
        return openPdfSource(st.pdf);
      });
    }
    if (officeIsOpen()) {
      return withProgress({ title: t("읽기 화면을 준비하는 중"), kind: k }, () => {
        const s = officeReadSource(makeUrl);
        if (!s) toast(t("이 문서는 읽기 모드를 쓸 수 없어요"));
        return s;
      });
    }
    return doc ? openHwpSource(doc, makeUrl) : null;
  },
  // 쪽 보기에서 화면 맨 위에 걸린 쪽(위 막대 아래로 70px 안에서 끝나는 쪽은 지나간 쪽으로 본다)
  currentPage: () => {
    const top = pagesEl.getBoundingClientRect().top + 70;
    const els = ext() === 'HWP' || ext() === 'HWPX' ? views.map((v) => v.el) : Array.from(pagesEl.querySelectorAll<HTMLElement>(':scope > .page'));
    const i = els.findIndex((e) => e.getBoundingClientRect().bottom > top);
    return Math.max(0, i);
  },
  showPage: (p) => {
    const els = ext() === 'HWP' || ext() === 'HWPX' ? views.map((v) => v.el) : Array.from(pagesEl.querySelectorAll<HTMLElement>(':scope > .page'));
    const el = els[Math.min(p, els.length - 1)];
    if (el) pagesEl.scrollTop = Math.max(0, el.offsetTop - 64);
  },
  beforeOpen: () => find.close(),
  onToggle: () => { syncReaderBtn(); requestAnimationFrame(() => layoutCapsule()); },
  toast,
  store,
});
$('btn-reader').addEventListener('click', () => {
  if (reader.isOpen()) { reader.close(true); return; } // 같은 단추로 나간다
  if (editing) { toast(t("고치는 중에는 읽기 모드를 쓸 수 없어요. 완료를 누른 뒤 눌러 주세요")); return; }
  if (!readable()) { toast(t("아직 이 형식은 쪽 보기만 돼요")); return; }
  void reader.open();
});

$('btn-more').addEventListener('click', () => {
  void (async () => {
    // 좁은 폰에서 캡슐에 못 들어간 단추(고치기·공유)를 시트 맨 위로 옮긴다. AI 요약은
    // 쪽 보기에서도 쓸 수 있게 연결돼 있을 때만 둔다(읽을 수 있는 문서에서만).
    const overflowLabel = (id: string) =>
      document.querySelector(`#capsule #${CSS.escape(id)} span`)?.textContent?.trim() || id;
    const overflowRows = capOverflow.map((id) =>
      `<button class="row" data-overflow="${id}"><span class="grow"><span class="t">${escapeHtml(overflowLabel(id))}</span></span></button>`,
    ).join('');
    const aiRow = currentDoc && readable() && await aiIsConnected().catch(() => false)
      ? `<button class="row" data-act="ai-sum"><span class="grow"><span class="t">${t("AI 요약")}</span><span class="s">${t("세 줄로 요약")}</span></span></button>`
      : '';
    openSheet(
      `<h2>${t("더보기")}</h2>
     <div class="group">
       ${overflowRows}${aiRow}
       <button class="row" data-act="find"><span class="grow"><span class="t">${t("찾기")}</span><span class="s">${t("문서에서 글자 찾기")}</span></span></button>
       <button class="row" data-act="ai"><span class="grow"><span class="t">${t("AI에게 넘기기")}</span><span class="s">${t("번호를 가린 글이나 파일을 내 AI 앱으로 보내요")}</span></span></button>
       <button class="row" data-act="report"><span class="grow"><span class="t">${t("문제 알리기")}</span><span class="s">${t("문서가 이상하게 보이면 메일로 알려 주세요")}</span></span></button>
       <button class="row" data-act="settings"><span class="grow"><span class="t">${t("설정")}</span><span class="s">${t("화면 밝기 · 색")}</span></span></button>
       <button class="row" data-act="about"><span class="grow"><span class="t">${t("도어웨스트 정보")}</span><span class="s">${t("만든 곳 · 오픈소스 고지")}</span></span></button>
     </div>`,
      (root) => {
        root.querySelectorAll<HTMLButtonElement>('[data-overflow]').forEach((row) => {
          row.addEventListener('click', () => {
            const id = row.dataset.overflow!;
            closeSheet();
            document.getElementById(id)?.click();
          });
        });
        root.querySelector('[data-act="ai-sum"]')?.addEventListener('click', () => {
          closeSheet();
          void summarizeCurrentDoc();
        });
        root.querySelector('[data-act="find"]')!.addEventListener('click', () => { closeSheet(); find.open(); });
      root.querySelector('[data-act="ai"]')!.addEventListener('click', () => {
        // 글 얻기는 요약과 같은 aiDocText(문단·표 구조, 띄어쓰기 유지). 진행 카드를 띄우고 AI 시트로 넘긴다.
        void withProgress({ title: t("AI에게 넘길 글 준비 중"), kind: ext() }, () =>
          openAiHandoffSheet({
            openSheet,
            closeSheet,
            toast,
            getText: () => aiDocText(),
            // "파일로": 문서 전체를 PDF 파일로 보낸다(만들기는 F3와 같은 길).
            sendFile: (anchor) => sendHandoffFile(anchor),
            // "파일로" 물어보기: 같은 한 끗으로 PDF를 만들어 첨부로 보낸다.
            buildPdf: () => buildSendPdf(stripExt(docName)),
          }),
        );
      });
      root.querySelector('[data-act="report"]')!.addEventListener('click', () => {
        // 문서에 관해서는 형식과 쪽 수만 넘긴다(이름·내용은 넘기지 않는다).
        // 상태 줄은 번역되므로("{n}쪽" 등) 글자 대신 마지막 숫자(쪽 수)를 읽는다.
        const pages = Number(/(\d+)\D*$/.exec(statusEl.textContent ?? '')?.[1] ?? 0);
        openReportSheet({ openSheet, closeSheet, toast }, currentDoc ? { kind: ext(), pages } : null);
      });
      root.querySelector('[data-act="settings"]')!.addEventListener('click', openSettings);
      root.querySelector('[data-act="about"]')!.addEventListener('click', openAbout);
    },
    );
  })();
});

function openSettings() {
  const dark = isDark();
  const modes: [Mode, string][] = [['system', t("시스템")], ['light', t("밝게")], ['dark', t("어둡게")]];
  const label = THEMES.find((th) => th[0] === theme())?.[1] ?? t("노을");
  const choice = getLocaleChoice();
  const langName = (code: string) => LANGUAGES.find((l) => l.code === code)?.name ?? code;
  const langSub = choice === "auto" ? t("기기 언어 따름 · {name}", { name: langName(deviceLocale()) }) : langName(choice);
  openSheet(
    `<h2>${t("설정")}</h2>
     <h3>${t("화면")}</h3>
     <div class="group">
       <div class="box"><span class="t" style="font-size:calc(15px * var(--fs));font-weight:600">${t("밝기")}</span>
         <div class="seg">${modes.map(([id, l]) => `<button data-mode="${id}" aria-pressed="${mode() === id}">${l}</button>`).join('')}</div>
       </div>
       <div class="box"><span class="t" style="font-size:calc(15px * var(--fs));font-weight:600">${t("색")} <span style="font-weight:500;color:var(--ink3)">· ${label}</span></span>
         <div class="swatches">${THEMES.map(([id, l, lc, dc]) => `<button data-theme="${id}" aria-label="${l}" aria-pressed="${theme() === id}" style="--sw:${dark ? dc : lc}"><span style="background:${dark ? dc : lc}"></span></button>`).join('')}</div>
       </div>
     </div>
     <h3>${t("언어")}</h3>
     <div class="group">
       <button class="row" data-act="lang"><span class="grow"><span class="t">${t("언어")}</span><span class="s">${langSub}</span></span>${CHEVRON}</button>
     </div>
     <h3>${t("문서 채우기")}</h3>
     <div class="group">
       <button class="row" data-act="myinfo"><span class="grow"><span class="t">${t("내 정보")}</span><span class="s">${settingsRowSubtitle()}</span></span>${CHEVRON}</button>
     </div>
     <h3>${t("AI 연결")}</h3>
     <div class="group">
       <button class="row" data-act="ai"><span class="grow"><span class="t">${t("AI 연결")}</span><span class="s" data-ai-sub>${t("키를 넣어 연결해요")}</span></span>${CHEVRON}</button>
     </div>
     <h3>${t("앱")}</h3>
     <div class="group">
       <button class="row" data-act="sample"><span class="grow"><span class="t">${t("견본 문서 열기")}</span><span class="s">${t("연습용 신청서로 채우기·서명 해 보기")}</span></span>${CHEVRON}</button>
       <button class="row" data-act="about"><span class="grow"><span class="t">${t("도어웨스트 정보")}</span><span class="s">${t("만든 곳 · 오픈소스 고지")}</span></span>${CHEVRON}</button>
       <div class="box"><span class="t" style="font-size:calc(15px * var(--fs));font-weight:600">${t("새 버전 알림")}</span>
         <div class="seg cols2">${[true, false].map((on) => `<button data-update="${on ? 'on' : 'off'}" aria-pressed="${storeUpdateOn() === on}">${on ? t("켜기") : t("끄기")}</button>`).join('')}</div>
       </div>
     </div>`,
    (root) => {
      const openMyInfo = () => openMyInfoSheet({ openSheet, toast, back: openSettings });
      void aiConfig().then((cfg) => {
        const sub = root.querySelector('[data-ai-sub]');
        // 연결·끊기 뒤 설정으로 돌아올 때 열린 문서의 "AI 요약" 탭도 맞춘다.
        if (currentDoc) sumPanel.setReady(!!cfg?.model && readable());
        if (sub) {
          sub.textContent = aiSettingsSubtitle(cfg);
          sub.classList.toggle('ai-on-sub', !!cfg?.model);
        }
      }).catch(() => {});
      root.querySelector('[data-act="ai"]')!.addEventListener('click', () => {
        void openAiConnectSheet({ openSheet, closeSheet, toast, back: openSettings });
      });
      root.querySelector('[data-act="myinfo"]')!.addEventListener('click', openMyInfo);
      root.querySelector('[data-act="about"]')!.addEventListener('click', openAbout);
      root.querySelector('[data-act="sample"]')!.addEventListener('click', () => { closeSheet(); void openSample(); });
      root.querySelector('[data-act="lang"]')!.addEventListener('click', openLangSheet);
      root.querySelectorAll<HTMLElement>('[data-update]').forEach((b) => b.addEventListener('click', () => { setStoreUpdateOn(b.dataset.update === 'on'); if (!storeUpdateOn()) $('store-update').hidden = true; openSettings(); }));
      root.querySelectorAll<HTMLElement>('[data-mode]').forEach((b) => b.addEventListener('click', () => { store.set('dw.mode', b.dataset.mode!); applyLook(); openSettings(); }));
      root.querySelectorAll<HTMLElement>('[data-theme]').forEach((b) => b.addEventListener('click', () => { store.set('dw.theme', b.dataset.theme!); applyLook(); openSettings(); }));
      // 정밀 펴기 파일 행: 파일이 받아져 있을 때만 스캔 묶음을 더한다(없으면 숨긴다).
      void preciseModelStatus().then((st) => {
        if (!st.installed || sheetEl.hidden) return;
        const appGroup = root.querySelector('[data-act="sample"]')?.closest('.group');
        if (!appGroup) return;
        const mb = Math.max(1, Math.round(st.bytes / 1_000_000)); // 받기 안내·진행 카드와 같은 10진 MB
        appGroup.insertAdjacentHTML('beforebegin',
          `<h3>${t("스캔")}</h3>
           <div class="group">
             <button class="row" data-act="precise-del"><span class="grow"><span class="t">${t("정밀 펴기 파일 지우기")}</span><span class="s">${mb}MB</span></span>${CHEVRON}</button>
           </div>`);
        root.querySelector('[data-act="precise-del"]')!.addEventListener('click', () => {
          openSheet(
            `<h2>${t("정밀 펴기 파일을 지울까요? 다시 쓰려면 다시 받아야 해요.")}</h2>
             <button type="button" class="mi-save" data-act="del">${tc("스캔", "지우기")}</button>
             <button type="button" class="mi-clear" data-act="cancel">${t("취소")}</button>`,
            (conf) => {
              conf.querySelector('[data-act="del"]')!.addEventListener('click', () => {
                void preciseModelDelete()
                  .then(() => toast(t("지웠어요")))
                  .catch(() => {}) // 못 지웠으면 알리지 않고 설정으로 돌아간다(행은 상태를 따라 남는다)
                  .finally(() => openSettings()); // 행이 사라진(또는 남은) 설정으로 돌아온다
              });
              conf.querySelector('[data-act="cancel"]')!.addEventListener('click', openSettings);
            },
          );
        });
      }).catch(() => {}); // 상태를 못 알아내면 행 없이 둔다(scan-native와 같은 규칙)
    },
  );
}

/** 언어 고르기: 기기 언어 따름 + 지원하는 언어 목록. 고르면 저장하고 다시 불러온다. */
function openLangSheet() {
  const choice = getLocaleChoice();
  const row = (code: LocaleChoice, label: string, lang?: string) => {
    const on = choice === code;
    return `<button type="button" class="row${on ? ' on' : ''}" data-lang="${code}" aria-pressed="${on}"${lang ? ` lang="${lang}"` : ''}><span class="grow"><span class="t">${label}</span></span>${on ? CHEVRON : ''}</button>`;
  };
  openSheet(
    `<h2>${t("언어")}</h2>
     <div class="group">
       ${row("auto", t("기기 언어 따름 · {name}", { name: LANGUAGES.find((l) => l.code === deviceLocale())?.name ?? deviceLocale() }))}
       ${LANGUAGES.map((l) => row(l.code, l.name, l.code)).join('')}
     </div>
     <div class="group">
       <button type="button" class="row" data-act="back"><span class="grow"><span class="t">${t("뒤로")}</span></span></button>
     </div>`,
    (root) => {
      root.querySelectorAll<HTMLElement>('[data-lang]').forEach((b) => b.addEventListener('click', () => {
        setLocaleChoice(b.dataset.lang as LocaleChoice);
        location.reload();
      }));
      root.querySelector('[data-act="back"]')!.addEventListener('click', openSettings);
    },
  );
}
$('btn-settings').addEventListener('click', openSettings);

// ── 견본 문서 ───────────────────────────────────────────────
// 문서가 없을 때도 열기·고치기·서명·보내기를 해 볼 수 있게, 앱에 든 합성 양식 하나를 새 문서로 넣어 연다.
async function openSample() {
  try {
    // 화면 언어가 ko가 아니면 영어 견본을 연다.
    const en = getLocale() !== 'ko';
    const name = en ? SAMPLE_EN_NAME : SAMPLE_NAME;
    const url = en ? sampleEnUrl : sampleUrl;
    showLoading(name, 0);
    await nextPaint();
    const bytes = new Uint8Array(await (await fetch(url)).arrayBuffer());
    const meta = await importBytes(name, bytes);
    await moveImportedIntoFolder([meta.id]);
    await openDoc(meta);
  } catch (err) {
    show('home');
    toast(t("견본 문서를 열지 못했어요"));
    console.error('sample open failed', err);
  }
}
$('btn-sample-empty').addEventListener('click', () => void openSample());

void showMacNotice($('mac-notice'), () => toast(t("외부 앱으로 열지 못했어요")));
startStoreUpdate($('store-update'), () => toast(t("외부 앱으로 열지 못했어요")));

// ── 도어웨스트 정보 ─────────────────────────────────────────
const CHEVRON = '<svg class="chev" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 6l6 6-6 6"/></svg>';
// 회사 로고: rchemist.io 홈페이지 머리글의 심볼(app/components/SiteHeader.tsx)과 같은 모양·색.
const RCHEMIST = '<svg class="maker-mark" width="34" height="34" viewBox="0 0 512 512" aria-hidden="true"><path fill="#FF5A1F" transform="translate(56.3,56.3) scale(0.78)" d="M498.1 5.6c10.1 7 15.4 19.1 13.5 31.2l-64 416c-1.5 9.7-7.4 18.2-16 23s-18.9 5.4-28 1.6L284 427.7l-68.5 74.1c-8.9 9.7-22.9 12.9-35.2 8.1S160 493.2 160 480l0-83.6c0-4 1.5-7.8 4.2-10.8L331.8 202.8c5.8-6.3 5.6-16-.4-22s-15.7-6.4-22-.7L106 360.8 17.7 316.6C7.1 311.3 .3 300.7 0 288.9s5.9-22.8 16.1-28.7l448-256c10.7-6.1 23.9-5.5 34 1.4z"/></svg>';
const PROMISES: [string, string, string][] = [
  [tk("무료"), tk("광고·구독 없음"), '<path d="M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z"/>'],
  [tk("내 폰 안에서"), tk("서버로 안 보내요"), '<rect x="7" y="3" width="10" height="18" rx="2.5"/><path d="M11 17.5h2"/>'],
  [tk("오픈소스"), tk("MIT 라이선스"), '<path d="M9 8l-4 4 4 4"/><path d="M15 8l4 4-4 4"/><path d="M13 6l-2 12"/>'],
];
let aboutFrom: Screen = 'home';
function openAbout() {
  closeSheet();
  if (current !== 'about') aboutFrom = current;
  const el = $('about');
  el.innerHTML = `
    <header class="about-bar"><button type="button" class="icon-btn" data-act="back" aria-label="${t("뒤로")}"><svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 18l-6-6 6-6"/></svg></button></header>
    <div class="about-scroll">
      <section class="about-hero">
        <div class="halo" aria-hidden="true"></div>
        ${ICON.replace('width="112" height="112"', 'width="96" height="96"')}
        <h1>${t("도어웨스트")}</h1>
        <p>${t("모든 문서의 문을 엽니다")}</p>
        <span class="chip" id="about-ver" hidden></span>
      </section>
      <h3>${t("이름의 뜻")}</h3>
      <section class="about-card">
        <div class="origin">
          <div class="glyph"><b>門</b><span>${t("문 · Door")}</span></div>
          <div class="glyph"><b>西</b><span>${t("서 · West")}</span></div>
        </div>
        <p class="note">${t("문(門)과 서(西)를 합쳐 Door·West")}</p>
      </section>
      <h3>${t("약속")}</h3>
      <section class="promises">
        ${PROMISES.map(([ti, c, d]) => `<div class="promise"><span class="badge"><svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg></span><b>${t(ti)}</b><span>${t(c)}</span></div>`).join('')}
      </section>
      <h3>${t("만든 곳")}</h3>
      <section class="about-card maker">
        <div class="maker-head">${RCHEMIST}<div><b class="wordmark">RCHEMIST</b><span>${t("알케미스트 주식회사")}</span></div></div>
        <p class="quote">${t("생각하는 시스템을 만듭니다.")}</p>
        <button type="button" class="row" data-url="https://rchemist.io"><span class="grow"><span class="t">${t("웹사이트")}</span><span class="s">rchemist.io</span></span>${CHEVRON}</button>
        <button type="button" class="row" data-url="mailto:service@rchemist.io"><span class="grow"><span class="t">${t("문의")}</span><span class="s">service@rchemist.io</span></span>${CHEVRON}</button>
      </section>
      <div class="group about-group">
        <button type="button" class="row" data-act="licenses"><span class="grow"><span class="t">${t("오픈소스 고지")}</span><span class="s">${t("이 앱에 쓰인 구성요소와 라이선스")}</span></span>${CHEVRON}</button>
      </div>
      <p class="about-foot">${t("© 2026 Rchemist Co., Ltd. · 광고와 추적 없음")}</p>
    </div>`;
  el.querySelector('[data-act="back"]')!.addEventListener('click', () => show(aboutFrom));
  // 웹사이트·문의는 바깥 앱으로만 연다. 받을 앱이 없으면 안내만 띄우고 정보 화면에 머문다.
  el.querySelectorAll<HTMLElement>('[data-url]').forEach((b) => b.addEventListener('click', () => {
    void (async () => {
      if (!(await openExternal(b.dataset.url ?? ''))) toast(t("외부 앱으로 열지 못했어요"));
    })();
  }));
  el.querySelector('[data-act="licenses"]')!.addEventListener('click', openLicenses);
  // 앱 버전(스토어 버전과 같음)은 네이티브에서 뒤늦게 받아 보여 준다. 못 구하면 칩을 숨긴 채 둔다.
  void getVersion().then((v) => {
    const chip = el.querySelector<HTMLElement>('#about-ver');
    if (chip && v) { chip.textContent = t("버전 {v}", { v }); chip.hidden = false; }
  }).catch(() => {});
  show('about');
}

async function openLicenses() {
  const { LICENSES } = await import('./licenses');
  const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;');
  openSheet(
    `<h2>${t("오픈소스 고지")}</h2>
     <p class="foot" style="margin-top:0">${t("도어웨스트는 아래 구성요소를 씁니다. 눌러서 라이선스 전문을 볼 수 있어요.")}</p>
     <div class="group">${LICENSES.map((l, i) => `
       <button type="button" class="row" data-lic="${i}" aria-expanded="false"><span class="grow"><span class="t">${l.name}</span><span class="s">${l.what} · ${l.license}</span></span>${CHEVRON}</button>
       <pre class="lic-text" id="lic-${i}" hidden>${esc(l.url + '\n\n' + l.text)}</pre>`).join('')}
     </div>`,
    (root) => root.querySelectorAll<HTMLElement>('[data-lic]').forEach((b) => b.addEventListener('click', () => {
      const pre = root.querySelector<HTMLElement>('#lic-' + b.dataset.lic)!;
      pre.hidden = !pre.hidden;
      b.setAttribute('aria-expanded', String(!pre.hidden));
    })),
  );
}

// ── 열기 시트 ───────────────────────────────────────────────
// 홈의 [+ 열기] → 파일에서 열기 · 종이 스캔하기 · 연습용 예제.
function openOpenSheet() {
  const scan = scanAvailable();
  openSheet(
    `<h2>${t("열기")}</h2>
     ${scan && !isAndroidScan() ? `<p class="foot" style="margin:-8px 8px 14px">${t("찍은 종이는 이 기기 안에서만 처리해요")}</p>` : ''}
     <div class="group">
       <button class="row" data-act="file"><span class="grow"><span class="t">${t("파일에서 열기")}</span><span class="s">${t("HWP · PDF · 오피스 문서 고르기")}</span></span>${CHEVRON}</button>
       ${scan ? `<button class="row" data-act="scan"><span class="grow"><span class="t">${t("종이 스캔하기")}</span><span class="s">${t("카메라로 찍어 PDF로 만들고 바로 채우기")}</span></span>${CHEVRON}</button>` : ''}
       <button class="row" data-act="sample"><span class="grow"><span class="t">${t("연습용 예제")}</span><span class="s">${t("연습용 신청서로 채우기·서명 해 보기")}</span></span>${CHEVRON}</button>
     </div>`,
    (root) => {
      root.querySelector('[data-act="file"]')!.addEventListener('click', () => { closeSheet(); $<HTMLInputElement>('file-input').click(); });
      root.querySelector('[data-act="scan"]')?.addEventListener('click', () => { closeSheet(); void openScan(); });
      root.querySelector('[data-act="sample"]')!.addEventListener('click', () => { closeSheet(); void openSample(); });
    },
  );
}
$('btn-open').addEventListener('click', openOpenSheet);

// 종이를 스캔해 PDF 작업 사본으로 넣고, 바로 고치기 상태로 연다(채우기·서명).
const SCAN_CONSENT_KEY = 'dw.scanConsent';
// Android 스캔의 글자 인식(과 카메라를 못 쓸 때의 대체 스캐너)은 Google Play 서비스(ML Kit)가 처리하므로, 처음 한 번 안내하고 동의를 받은 뒤에만 연다.
function askScanConsent(): Promise<boolean> {
  if (!isAndroidScan() || store.get(SCAN_CONSENT_KEY) === '1') return Promise.resolve(true);
  return new Promise((resolve) => {
    let answered = false;
    const answer = (ok: boolean) => { if (answered) return; answered = true; sheetCancel = null; if (ok) store.set(SCAN_CONSENT_KEY, '1'); scrimEl.removeEventListener('click', cancel); closeSheet(); resolve(ok); };
    const cancel = () => answer(false);
    sheetCancel = cancel;
    scrimEl.addEventListener('click', cancel);
    openSheet(
      `<h2>${t("종이 스캔 안내")}</h2>
       <p class="foot" style="margin:-8px 8px 14px">${t("촬영은 도어웨스트가 하고, 찍은 종이의 글자 읽기는 Google Play 서비스(Google)가 맡아요(카메라를 못 쓰는 기기에서는 스캔 전체). 도어웨스트는 찍은 사진을 받지 않고, 만든 PDF는 이 기기에만 저장돼요.")}</p>
       <div class="group">
         <button class="row" data-act="ok"><span class="grow"><span class="t">${t("동의하고 스캔")}</span></span></button>
         <button class="row" data-act="no"><span class="grow"><span class="t">${t("취소")}</span></span></button>
       </div>`,
      (root) => {
        root.querySelector('[data-act="ok"]')!.addEventListener('click', () => answer(true));
        root.querySelector('[data-act="no"]')!.addEventListener('click', () => answer(false));
      },
    );
  });
}

async function openScan() {
  if (!(await askScanConsent())) return;
  const scanned = await scanPaperToPdf(toast);
  if (!scanned) return;
  try {
    showLoading(scanned.name, scanned.bytes.length);
    await nextPaint();
    const meta = await importBytes(scanned.name, scanned.bytes);
    await moveImportedIntoFolder([meta.id]);
    homeActions.openDocAndEdit(meta);
  } catch (err) {
    show('home');
    toast(t("스캔한 문서를 열지 못했어요"));
    console.error('scan open failed', err);
  }
}

$<HTMLInputElement>('file-input').addEventListener('change', async (e) => {
  const input = e.target as HTMLInputElement;
  const f = input.files?.[0];
  input.value = '';
  if (!f) return;
  try {
    // 고른 파일도 문서로 넣어 작업 사본을 만든 뒤 연다. 큰 파일은 읽기·넣기도 걸리므로 여는 카드를 먼저 띄운다.
    showLoading(f.name, f.size);
    await nextPaint();
    const bytes = new Uint8Array(await f.arrayBuffer());
    const meta = await importBytes(f.name, bytes);
    await moveImportedIntoFolder([meta.id]);
    await openDoc(meta);
  } catch (err) {
    show('home');
    toast(t("문서를 열지 못했어요"));
    console.error('S0 import failed', err);
  }
});

// ── 처음 켰을 때 ────────────────────────────────────────────
// 홈 아이콘으로 처음 켰을 때만 세 장을 보여 준다. 공유 메뉴로 처음 켜면 바로 문서를 연다.
const CARDS: [string, string][] = [
  [`${t("첨부파일을 누르고")}<br>${t("도어웨스트를 고르세요")}`, t("메일이나 메신저로 온 HWP, PDF, 오피스 문서를 그 자리에서 엽니다.")],
  [`${t("칸을 톡,")}<br>${t("쓰면 끝")}`, t("고치기를 누르고 빈칸이든 본문이든 눌러서 쓰세요. 서명은 손가락으로 쓱.")],
  [`${t("보낼 땐")}<br>${t("받은 모양 그대로")}`, t("HWP는 HWP로, PDF는 PDF로 돌려보내요. 받은 원본은 손대지 않고 남겨 둡니다.")],
];
const ICON = '<svg width="112" height="112" viewBox="0 0 100 100" aria-hidden="true"><rect width="100" height="100" rx="22.4" fill="#CC4419"/><path d="M28 16 H60 L72 28 V84 H58 V58 A8 8 0 0 0 42 58 V84 H28 Z" fill="#fff"/><path d="M60 16 V28 H72 Z" fill="#000" opacity="0.14"/></svg>';
function showOnboarding(step = 0) {
  const el = $('onboarding');
  const finish = () => { store.set('dw.onboarded', '1'); show('home'); };
  el.innerHTML = `<button class="ob-skip">${t("건너뛰기")}</button><div class="ob-art">${ICON}</div>
    <div class="ob-text"><h2>${CARDS[step][0]}</h2><p>${CARDS[step][1]}</p></div>
    <div class="ob-dots">${CARDS.map((_, i) => `<i class="${i === step ? 'on' : ''}"></i>`).join('')}</div>
    <button class="ob-next">${step === CARDS.length - 1 ? t("시작하기") : t("다음")}</button>`;
  el.querySelector('.ob-skip')!.addEventListener('click', finish);
  el.querySelector('.ob-next')!.addEventListener('click', () => (step === CARDS.length - 1 ? finish() : showOnboarding(step + 1)));
  show('onboarding');
}

// 안드로이드 시스템 뒤로 가기(back.ts): 시트 → 찾기 → 입력 칸 → 고치기 마치기 → 홈 → 앱 닫기.
installBack({
  screen: () => (current === 'home' && folderRoute != null ? 'folder' : current),
  editing: () => editing,
  closeSheet: closeSheetByBack,
  closeFind: () => find.close(),
  closeReader: () => { if (!reader.isOpen()) return false; reader.close(true); return true; },
  closeSelection: closeSelectForBack,
  finishEdit: () => $('btn-done').click(),
  leaveDoc: () => $('btn-back').click(),
  leaveAbout: () => show(aboutFrom),
  leaveFolder: () => leaveFolderScreen(),
});
// 문서 화면 상단의 즐겨찾기 별(home-list.ts).
wireFavButton($<HTMLButtonElement>('btn-fav'), () => currentDoc, toast);

// ── 시작 ────────────────────────────────────────────────────
async function boot() {
  mark('js_start');
  wasmReady = init({ module_or_path: wasmUrl }).then(() => { setImageLoadedCallback(onImageLoaded); mark('wasm_ready'); });
  bindHwpReady(wasmReady); // 썸네일 뒷채우기도 같은 초기화를 기다린다
  // 켜져 있는 동안 받은 문서(iOS): 고친 내용을 먼저 저장하고 새 문서를 연다. 부팅 확인보다 먼저 등록해 틈을 없앤다.
  const catchUpIncoming = await listenIncoming(async (meta) => {
    if (dirty || officeDirty()) await withProgress({ title: t("저장하는 중"), kind: ext() }, saveWorkingCopy).catch(() => {});
    store.set('dw.onboarded', '1');
    await openDoc(meta);
  });
  // 받아 둔 문서가 있으면 목록에 넣고 바로 연다(공유·측정 투입 모두 이 길을 지난다).
  const imported = await importIncoming().catch(() => null);
  if (imported) {
    store.set('dw.onboarded', '1'); // 공유로 처음 켠 사람에게는 안내를 건너뛴다.
    await openDoc(imported);
  } else if (!store.get('dw.onboarded')) {
    showOnboarding();
  } else {
    show('home');
  }
  // Android는 공유 파일을 UI 밖에서 복사하다가 위 가져오기 뒤·등록 전에 끝나 이벤트를 놓칠 수 있다. 한 번 더 줍는다.
  catchUpIncoming();
}

boot().catch((e) => { statusEl.textContent = t("열기 실패"); toast(String(e)); console.error('S0 error', e); });
