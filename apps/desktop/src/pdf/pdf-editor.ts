// PDF 탭: PDF.js로 쪽을 그리고(보이는 쪽만), 그 위에 글자 층·찾기 표시·양식 칸·놓은 것을 얹는다.
// 고친 내용은 pdf-doc.ts의 상태에만 있고, 저장할 때 원본에 굽는다(pdf-save.ts — 쓰기 모듈은 폰 앱과 같다).
// 쪽 위 좌표는 모두 pt이며 배율은 CSS 변수 --s 하나로 따라간다.
import '../../../mobile/src/polyfills'; // PDF.js 글자 읽기가 옛 WebKit에서도 되게
import { getDocument, GlobalWorkerOptions, TextLayer } from 'pdfjs-dist/legacy/build/pdf.mjs';
import type { PDFDocumentLoadingTask, PDFDocumentProxy, PDFPageProxy } from 'pdfjs-dist';
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import { findPdfSlots, type PdfFieldInfo, type PdfFillSlot } from '../../../mobile/src/fill-match';
import { pickFieldHint } from '../../../mobile/src/fill-words';
import krFontUrl from '../../../mobile/src/fonts/NotoSansKR-Form.woff?url';
import jpFontUrl from '../../../mobile/src/fonts/NotoSansJP-Form.woff?url';
import scFontUrl from '../../../mobile/src/fonts/NotoSansSC-Form.woff?url';
import tcFontUrl from '../../../mobile/src/fonts/NotoSansTC-Form.woff?url';
import { searchPdf, type FindRect } from '../../../mobile/src/pdf-find';
import { freeSpot, type Rect } from '../../../mobile/src/pdf-free-spot';
import { aboveLabel, boxTop, leftLabel, nearbySize, pagePieces, type Piece } from '../../../mobile/src/pdf-labels';
import { hasDigitalSignature } from '../../../mobile/src/pdf-signed';
import type { FormFontKind } from '../../../mobile/src/pdf-write';
import { signMime, type SignImage } from '../../../mobile/src/sign';
import type { DocEditor, EditorCommand } from '../editors';
import { onAway } from '../away';
import { notice } from '../dialog';
import { currentLang, t, tx } from '../i18n';
import { svg } from '../icons';
import { PdfHistory, type FieldValue, type Item, type RedactItem, type SignItem, type TextItem } from './pdf-doc';
import { buildPdf, type FieldKind } from './pdf-save';
import { suggestionList } from './pdf-myinfo';
import './pdf.css';

GlobalWorkerOptions.workerSrc = workerUrl;

const FONT_URL: Record<FormFontKind, string> = { kr: krFontUrl, jp: jpFontUrl, sc: scFontUrl, tc: tcFontUrl };
/** 100%일 때 pt 하나가 차지하는 CSS px. */
const PT = 96 / 72;
const FIT_MAX_WIDTH = 900;
const SIGN_W_PT = (30 / 25.4) * 72; // 30mm
const SIGN_MAX_H_PT = 3 * 72;
const MAX_CANVAS_PIXELS = 16_000_000;

export type PdfTool = 'select' | 'text' | 'sign' | 'mark' | 'date' | 'redact';

type Widget = {
  subtype: string; fieldType?: string; fieldName?: string; fieldValue?: unknown; rect: number[];
  readOnly?: boolean; hidden?: boolean; checkBox?: boolean; radioButton?: boolean;
  exportValue?: string; buttonValue?: string; maxLen?: number; alternativeText?: string;
};
type Field = {
  name: string; kind: FieldKind; page: number; rect: [number, number, number, number]; on?: string;
  maxLen?: number; alt: string | null; original: FieldValue; el: HTMLButtonElement;
};
type View = {
  el: HTMLDivElement; over: HTMLDivElement; hits: HTMLDivElement; w: number; h: number;
  canvas: HTMLCanvasElement | null; text: HTMLDivElement | null; layer: TextLayer | null;
  drawn: boolean; seq: number;
};
type OpenInput = {
  el: HTMLInputElement;
  changed(): boolean;
  commit(): void;
  cancel(): void;
  /** 적던 글을 그 기록에 넣는다(입력 칸은 닫지 않는다). */
  apply(history: PdfHistory): void;
};

const calc = (v: number): string => `calc(var(--s) * ${v}px)`;

function place(el: HTMLElement, x: number, y: number, w?: number, h?: number): void {
  el.style.left = calc(x);
  el.style.top = calc(y);
  if (w !== undefined) el.style.width = calc(w);
  if (h !== undefined) el.style.height = calc(h);
}

function make<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text?: string): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = className;
  if (text !== undefined) e.textContent = text;
  return e;
}

function iconButton(icon: string, label: string, run: () => void, className = 'pdf-icon'): HTMLButtonElement {
  const b = make('button', className);
  b.type = 'button';
  b.title = label;
  b.setAttribute('aria-label', label);
  b.innerHTML = svg(icon);
  b.addEventListener('click', (e) => {
    e.stopPropagation();
    run();
  });
  return b;
}

export class PdfEditor implements DocEditor {
  readonly container: HTMLElement;
  private readonly scroller = make('div', 'pdf-scroll');
  private readonly pagesEl = make('div', 'pdf-pages tool-select');
  private readonly history = new PdfHistory();
  private base: Uint8Array = new Uint8Array();
  private password: string | undefined;
  private task: PDFDocumentLoadingTask | null = null;
  private pdf: PDFDocumentProxy | null = null;
  private views: View[] = [];
  private fields: Field[] = [];
  private kinds = new Map<string, FieldKind>();
  private pieces = new Map<number, Promise<Piece[]>>();
  private observer: IntersectionObserver | null = null;
  private resizer: ResizeObserver | null = null;
  private input: OpenInput | null = null;
  private selected: number | null = null;
  private tool: PdfTool = 'select';
  /** 누르는 순간(pointerdown) 무엇을 놓았으면, 뒤따르는 click이 아래 칸을 열지 않게 한다. */
  private placed = false;
  private pendingSign: SignImage | null = null;
  private fit = true;
  private cssPerPt = PT;
  private signUrls = new Map<SignImage, string>();
  private savedBytes = new WeakMap<Uint8Array, number>();
  private signatureAccepted = false;
  /** 되살린 임시 보관본을 원본으로 싣고 있다. */
  private recovered = false;
  /** 입력 칸에 친 횟수(임시 보관본의 편집 번호). */
  private typed = 0;
  private composing = false;
  private pressing = false;
  private readonly offAway = onAway(() => {
    this.pressing = false;
    this.composing = false;
  });
  private destroyed = false;
  private abortPassword: (() => void) | null = null;
  private dirtyCb: (() => void) | null = null;
  private stateCbs = new Set<() => void>();
  private pageCbs = new Set<(page: number, count: number) => void>();
  private wasDirty = false;
  private page = 1;
  // 찾기
  private findBar: HTMLElement | null = null;
  private findHits: { page: number; rects: FindRect[] }[] = [];
  private findIndex = -1;
  private findSeq = 0;
  private findCount: HTMLElement | null = null;

  constructor() {
    this.container = make('div', 'pdf-view');
    this.container.tabIndex = 0;
    this.scroller.append(this.pagesEl);
    this.container.append(this.scroller);
    this.container.addEventListener('keydown', (e) => this.onKey(e));
    this.scroller.addEventListener('scroll', () => this.trackPage(), { passive: true });
    this.pagesEl.addEventListener('pointerdown', (e) => this.onPagePointer(e));
  }

  // ── 열기 ─────────────────────────────────────
  async load(bytes: Uint8Array, name: string): Promise<void> {
    this.base = bytes;
    const done = this.busy(t('문서를 여는 중'));
    try {
      let password: string | undefined;
      for (;;) {
        // PDF.js는 data를 워커로 넘기므로 사본을 준다(원본 바이트는 저장에 쓴다).
        this.task = getDocument({ data: bytes.slice(), password });
        try {
          this.pdf = await this.task.promise;
          this.password = password;
          break;
        } catch (e) {
          void this.task.destroy().catch(() => {});
          this.task = null;
          if ((e as { name?: string } | null)?.name !== 'PasswordException' || this.destroyed) throw e;
          done();
          const next = await this.askPassword(name, password !== undefined);
          if (next === null) throw new Error('cancelled');
          password = next;
        }
      }
      await this.layout();
      if (this.destroyed) return;
    } finally {
      done();
    }
  }

  /** 0.5초 넘게 걸리는 일에는 진행 표시를 띄운다. 돌려준 함수로 거둔다. */
  busy(label: string): () => void {
    let el: HTMLElement | null = null;
    const timer = window.setTimeout(() => {
      el = make('div', 'pdf-busy');
      el.setAttribute('role', 'status');
      el.append(make('span', 'pdf-spin'), make('span', '', label));
      this.container.append(el);
    }, 500);
    return () => {
      window.clearTimeout(timer);
      el?.remove();
    };
  }

  private askPassword(name: string, wrong: boolean): Promise<string | null> {
    return new Promise((resolve) => {
      const form = make('form', 'pdf-lock');
      const title = make('div', 'pdf-lock-title', t('암호가 걸린 문서입니다'));
      const file = make('div', 'pdf-lock-name', name);
      const input = make('input', 'pdf-lock-input');
      input.type = 'password';
      input.setAttribute('aria-label', t('문서 암호'));
      input.placeholder = t('문서 암호');
      const warn = make('div', 'pdf-lock-wrong', wrong ? t('암호가 맞지 않습니다') : '');
      const row = make('div', 'dialog-buttons');
      const ok = make('button', 'dw-btn primary', t('열기'));
      ok.type = 'submit';
      const cancel = make('button', 'dw-btn', t('취소'));
      cancel.type = 'button';
      row.append(ok, cancel);
      form.append(title, file, input, warn, row);
      this.container.append(form);
      const finish = (value: string | null): void => {
        this.abortPassword = null;
        form.remove();
        resolve(value);
      };
      this.abortPassword = () => finish(null);
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        if (input.value) finish(input.value);
      });
      cancel.addEventListener('click', () => finish(null));
      window.setTimeout(() => input.focus(), 0);
    });
  }

  private async layout(): Promise<void> {
    const pdf = this.pdf!;
    // 쪽 크기를 먼저 모두 읽어 스크롤 길이를 처음부터 맞춘다. 그림은 보일 때 그린다.
    const pages = await Promise.all(Array.from({ length: pdf.numPages }, (_, i) => pdf.getPage(i + 1)));
    for (const [i, page] of pages.entries()) {
      const vp = page.getViewport({ scale: 1 });
      const el = make('div', 'pdf-page');
      el.dataset.page = String(i);
      el.style.width = calc(vp.width);
      el.style.height = calc(vp.height);
      const hits = make('div', 'pdf-hits');
      const over = make('div', 'pdf-over');
      el.append(hits, over);
      this.pagesEl.append(el);
      this.views.push({ el, over, hits, w: vp.width, h: vp.height, canvas: null, text: null, layer: null, drawn: false, seq: 0 });
    }
    for (const [i, page] of pages.entries()) await this.collectFields(page, i);
    this.applyScale();
    this.observer = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const i = Number((e.target as HTMLElement).dataset.page);
          if (e.isIntersecting) void this.draw(i);
          else this.drop(i);
        }
      },
      { root: this.scroller, rootMargin: '100% 0px' },
    );
    for (const v of this.views) this.observer.observe(v.el);
    this.resizer = new ResizeObserver(() => {
      if (this.fit && this.scroller.clientWidth > 0) this.applyScale();
    });
    this.resizer.observe(this.scroller);
  }

  private async collectFields(page: PDFPageProxy, i: number): Promise<void> {
    const vp = page.getViewport({ scale: 1 });
    const annotations = (await page.getAnnotations({ intent: 'display' })) as Widget[];
    for (const a of annotations) {
      if (a.subtype !== 'Widget' || a.readOnly || a.hidden || !a.fieldName) continue;
      let kind: FieldKind;
      if (a.fieldType === 'Tx') kind = 'text';
      else if (a.fieldType === 'Btn' && a.checkBox) kind = 'check';
      else if (a.fieldType === 'Btn' && a.radioButton && a.buttonValue) kind = 'radio';
      else continue; // 목록·콤보·서명 칸·누름 단추는 다루지 않는다(폰 앱과 같다).
      const [x1, y1] = vp.convertToViewportPoint(a.rect[0], a.rect[1]);
      const [x2, y2] = vp.convertToViewportPoint(a.rect[2], a.rect[3]);
      const rect: Field['rect'] = [Math.min(x1, x2), Math.min(y1, y2), Math.abs(x2 - x1), Math.abs(y2 - y1)];
      const raw = a.fieldValue;
      const original: FieldValue =
        kind === 'text' ? (typeof raw === 'string' ? raw : Array.isArray(raw) ? raw.join(', ') : '')
          : kind === 'check' ? typeof raw === 'string' && raw !== 'Off' && raw === a.exportValue
            : typeof raw === 'string' ? raw : 'Off';
      const el = make('button', `pdf-field ${kind}`);
      el.type = 'button';
      el.setAttribute('aria-label', a.alternativeText || a.fieldName);
      place(el, ...rect);
      const field: Field = {
        name: a.fieldName, kind, page: i, rect, on: a.buttonValue, maxLen: a.maxLen || undefined,
        alt: a.alternativeText || null, original, el,
      };
      el.addEventListener('click', (e) => {
        e.stopPropagation();
        const swallow = this.placed && e.detail > 0; // 키보드로 누른 것(detail 0)은 삼키지 않는다
        this.placed = false;
        if (!swallow) this.tapField(field);
      });
      this.views[i].over.append(el);
      this.fields.push(field);
      this.kinds.set(field.name, kind);
    }
  }

  // ── 그리기 ───────────────────────────────────
  private async draw(i: number): Promise<void> {
    const v = this.views[i];
    const pdf = this.pdf;
    if (!pdf || !v || v.drawn) return;
    v.drawn = true;
    const seq = ++v.seq;
    try {
      const page = await pdf.getPage(i + 1);
      if (seq !== v.seq) return;
      const scale = this.cssPerPt;
      const dpr = window.devicePixelRatio || 1;
      const ratio = Math.min(dpr, Math.sqrt(MAX_CANVAS_PIXELS / Math.max(1, v.w * v.h * scale * scale)));
      const viewport = page.getViewport({ scale: scale * ratio });
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(1, Math.floor(viewport.width));
      canvas.height = Math.max(1, Math.floor(viewport.height));
      await page.render({ canvas, viewport }).promise;
      if (seq !== v.seq) {
        canvas.width = canvas.height = 0;
        return;
      }
      release(v.canvas);
      v.canvas = canvas;
      v.el.prepend(canvas);
      if (!v.text) {
        const text = make('div', 'textLayer');
        v.el.insertBefore(text, v.hits);
        v.text = text;
        v.layer = new TextLayer({ textContentSource: page.streamTextContent(), container: text, viewport: page.getViewport({ scale }) });
        await v.layer.render();
      }
    } catch (e) {
      if (seq === v.seq && !this.destroyed) {
        v.drawn = false; // 다시 화면에 들어오면 다시 그린다
        console.warn('DW pdf draw failed', i, e);
      }
    }
  }

  private drop(i: number): void {
    const v = this.views[i];
    if (!v) return;
    v.seq += 1;
    v.drawn = false;
    release(v.canvas);
    v.canvas = null;
    v.layer?.cancel();
    v.layer = null;
    v.text?.remove();
    v.text = null;
  }

  // ── 배율·쪽 ──────────────────────────────────
  private fitScale(): number {
    const first = this.views[0];
    const width = this.scroller.clientWidth;
    if (!first || width <= 0) return PT;
    return Math.max(0.1, Math.min(width - 48, FIT_MAX_WIDTH)) / first.w;
  }

  private applyScale(next = this.fit ? this.fitScale() : this.cssPerPt): void {
    const changed = Math.abs(next - this.cssPerPt) > 0.001;
    const ratio = this.scroller.scrollHeight ? this.scroller.scrollTop / this.scroller.scrollHeight : 0;
    this.cssPerPt = next;
    this.pagesEl.style.setProperty('--s', String(next));
    this.pagesEl.style.setProperty('--total-scale-factor', String(next));
    if (!changed) return;
    this.scroller.scrollTop = ratio * this.scroller.scrollHeight;
    // 새 배율로 다시 그린다. 그리는 동안은 옛 그림이 CSS로 늘어나 보인다.
    this.views.forEach((v, i) => {
      if (!v.drawn) return;
      v.drawn = false;
      void this.draw(i);
    });
    this.changed();
  }

  get zoomLevel(): number {
    return this.cssPerPt / PT;
  }

  setZoom(level: number): void {
    this.fit = false;
    this.applyScale(Math.min(4, Math.max(0.25, level)) * PT);
  }

  get pageCount(): number {
    return this.views.length;
  }

  get visiblePage(): number {
    return this.page;
  }

  statusText(): string {
    return this.views.length ? tx('{c} / {t}쪽', { c: this.page, t: this.views.length }) : '';
  }

  private trackPage(): void {
    const middle = this.scroller.getBoundingClientRect().top + this.scroller.clientHeight / 2;
    // 쪽은 위에서 아래로 놓이므로 이분 탐색으로 찾는다(수백 쪽에서도 가볍게).
    let lo = 0;
    let hi = this.views.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (this.views[mid].el.getBoundingClientRect().bottom < middle) lo = mid + 1;
      else hi = mid;
    }
    if (lo + 1 === this.page) return;
    this.page = lo + 1;
    for (const cb of this.pageCbs) cb(this.page, this.views.length);
  }

  gotoPage(page: number): void {
    const v = this.views[page - 1];
    if (!v) return;
    this.scroller.scrollTop += v.el.getBoundingClientRect().top - this.scroller.getBoundingClientRect().top - 8;
    this.trackPage();
  }

  onVisiblePageChanged(cb: (page: number, count: number) => void): () => void {
    this.pageCbs.add(cb);
    return () => this.pageCbs.delete(cb);
  }

  /** 쪽 하나를 폭 width의 흰 바탕 PNG(base64)로. 암호 문서는 내용이 앱 자료에 남지 않게 만들지 않는다. */
  async renderPng(i: number, width: number): Promise<string | null> {
    if (!this.pdf || this.password !== undefined) return null;
    const canvas = await this.renderThumb(i, width);
    return canvas?.toDataURL('image/png').split(',')[1] ?? null;
  }

  async renderThumb(i: number, width: number): Promise<HTMLCanvasElement | null> {
    const pdf = this.pdf;
    if (!pdf) return null;
    const page = await pdf.getPage(i + 1);
    const viewport = page.getViewport({ scale: width / page.getViewport({ scale: 1 }).width });
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(viewport.width));
    canvas.height = Math.max(1, Math.round(viewport.height));
    await page.render({ canvas, viewport }).promise;
    return canvas;
  }

  // ── 도구 ─────────────────────────────────────
  get activeTool(): PdfTool {
    return this.tool;
  }

  setTool(tool: PdfTool, sign: SignImage | null = null): void {
    this.input?.commit();
    this.tool = tool;
    this.pendingSign = sign;
    this.pagesEl.className = `pdf-pages tool-${tool}`;
    this.select(null);
    this.changed();
  }

  /** 상태(도구·되돌리기·배율)가 바뀔 때 명령 막대가 다시 읽는다. */
  onState(cb: () => void): () => void {
    this.stateCbs.add(cb);
    return () => this.stateCbs.delete(cb);
  }

  private changed(): void {
    const dirty = this.isDirty();
    if (dirty !== this.wasDirty) {
      this.wasDirty = dirty;
      this.dirtyCb?.();
    }
    for (const cb of this.stateCbs) cb();
  }

  private piecesFor(i: number): Promise<Piece[]> {
    let p = this.pieces.get(i);
    if (!p) {
      const pdf = this.pdf!;
      p = pdf
        .getPage(i + 1)
        .then((page) => pagePieces(page, page.getViewport({ scale: 1 })))
        .catch(() => []);
      this.pieces.set(i, p);
    }
    return p;
  }

  private point(i: number, e: PointerEvent): { x: number; y: number } {
    const r = this.views[i].el.getBoundingClientRect();
    const v = this.views[i];
    return {
      x: Math.min(v.w, Math.max(0, (e.clientX - r.left) / this.cssPerPt)),
      y: Math.min(v.h, Math.max(0, (e.clientY - r.top) / this.cssPerPt)),
    };
  }

  private onPagePointer(e: PointerEvent): void {
    this.placed = false;
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (target.closest('.pdf-item, .pdf-input, .pdf-suggest')) return;
    const pageEl = target.closest<HTMLElement>('.pdf-page');
    if (!pageEl) return;
    const i = Number(pageEl.dataset.page);
    // 칸은 click에서 처리한다(체크·라디오 칸에 댄 표시도). 놓을 것이 있으면 칸 위에도 놓는다.
    const field = target.closest('.pdf-field');
    if (field && (this.tool === 'select' || this.tool === 'text' || (this.tool === 'mark' && !field.classList.contains('text')))) return;
    const at = this.point(i, e);
    if (this.tool === 'select') {
      this.select(null);
      return;
    }
    e.preventDefault();
    this.input?.commit();
    this.placed = !!field;
    if (this.tool === 'redact') this.drawRedact(i, at);
    else if (this.tool === 'text') void this.newText(i, at);
    else if (this.tool === 'date') void this.addDate(i, at);
    else if (this.pendingSign) void this.placeSign(i, at, this.pendingSign);
  }

  private async placeSign(i: number, at: { x: number; y: number }, sign: SignImage): Promise<void> {
    const v = this.views[i];
    let w = sign.wMm ? (sign.wMm / 25.4) * 72 : SIGN_W_PT;
    let h = (w * sign.hPx) / Math.max(1, sign.wPx);
    if (h > SIGN_MAX_H_PT) {
      h = SIGN_MAX_H_PT;
      w = (h * sign.wPx) / Math.max(1, sign.hPx);
    }
    const mark = sign.desc === '표시';
    const once = this.tool === 'sign';
    let rect: Rect = { x: Math.min(Math.max(0, at.x - w / 2), Math.max(0, v.w - w)), y: Math.min(Math.max(0, at.y - h / 2), Math.max(0, v.h - h)), w, h };
    if (once) this.setTool('select');
    if (!mark) {
      // 날짜·성명 줄 위에 얹히지 않게 빈 곳으로 민다(체크 표시는 누른 자리 그대로).
      const blocks: Rect[] = (await this.piecesFor(i)).map((p) => ({ x: p.left, y: p.y - p.h, w: p.right - p.left, h: p.h * 1.2 }));
      for (const item of this.history.state.items) if (item.page === i && item.kind === 'sign') blocks.push(item);
      const spot = freeSpot(rect, blocks, { w: v.w, h: v.h });
      rect = spot.rect;
      if (spot.moved) notice(t('글자를 가리지 않게 빈 곳에 놓았습니다'));
    }
    if (this.destroyed) return;
    const item = this.history.add<SignItem>({ kind: 'sign', page: i, x: rect.x, y: rect.y, w, h, sign });
    this.selected = mark ? null : item.id;
    this.render();
  }

  private async newText(i: number, at: { x: number; y: number }): Promise<void> {
    const pieces = await this.piecesFor(i);
    if (this.destroyed) return;
    const size = nearbySize(pieces, at.y);
    const y = boxTop(pieces, at.y, size);
    this.openInput({
      page: i, x: at.x, y, w: 180, h: size * 1.3, size, value: '',
      label: t('넣을 글자'),
      hint: pickFieldHint([leftLabel(pieces, [at.x, y, 0, size])]),
      put: (history, text) => {
        if (!text) return;
        history.add<TextItem>({ kind: 'text', page: i, x: at.x, y, size, text });
      },
    });
  }

  private editText(item: TextItem): void {
    this.openInput({
      page: item.page, x: item.x, y: item.y, w: 180, h: item.size * 1.3, size: item.size, value: item.text,
      label: t('넣을 글자'), hint: null,
      put: (history, text) => (text ? history.update(item.id, { text }) : history.remove(item.id)),
    });
  }

  private async addDate(i: number, at: { x: number; y: number }): Promise<void> {
    const pieces = await this.piecesFor(i);
    if (this.destroyed) return;
    const size = nearbySize(pieces, at.y);
    const now = new Date();
    const text = currentLang() === 'ko'
      ? `${now.getFullYear()}. ${now.getMonth() + 1}. ${now.getDate()}.`
      : new Intl.DateTimeFormat('en', { year: 'numeric', month: '2-digit', day: '2-digit' }).format(now);
    this.history.add<TextItem>({ kind: 'text', page: i, x: at.x, y: boxTop(pieces, at.y, size), size, text });
    this.render();
  }

  private drawRedact(i: number, from: { x: number; y: number }): void {
    this.pressing = true;
    const v = this.views[i];
    const ghost = make('div', 'pdf-redact drawing');
    v.over.append(ghost);
    let to = from;
    const box = (): Rect => ({ x: Math.min(from.x, to.x), y: Math.min(from.y, to.y), w: Math.abs(to.x - from.x), h: Math.abs(to.y - from.y) });
    const move = (e: PointerEvent): void => {
      to = this.point(i, e);
      const r = box();
      place(ghost, r.x, r.y, r.w, r.h);
    };
    const up = (): void => {
      this.pressing = false;
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
      ghost.remove();
      let r = box();
      // 끌지 않고 누르기만 했으면 번호 한 줄 크기 상자.
      if (r.w * this.cssPerPt < 6 && r.h * this.cssPerPt < 6) r = { x: Math.max(0, from.x - 60), y: Math.max(0, from.y - 9), w: 120, h: 18 };
      if (r.w < 4 || r.h < 4 || this.destroyed) return;
      const first = !this.history.state.items.some((it) => it.kind === 'redact');
      this.history.add<RedactItem>({ kind: 'redact', page: i, ...r });
      this.render();
      if (first) notice(t('저장하면 가린 쪽은 그림으로 바뀌어 아래 글자까지 지워집니다'));
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
    place(ghost, from.x, from.y, 0, 0);
  }

  // ── 칸 ───────────────────────────────────────
  private valueOf(f: Field): FieldValue {
    const values = this.history.state.values;
    return values.has(f.name) ? values.get(f.name)! : f.original;
  }

  private setFields(changes: { field: Field; value: FieldValue }[]): void {
    this.history.setValues(changes.map((c) => ({ name: c.field.name, value: c.value, original: c.field.original })));
    this.render();
  }

  private tapField(f: Field): void {
    if (this.tool !== 'select' && this.tool !== 'text') {
      // 체크·라디오 칸에 표시를 대면 칸 자체를 켠다(파일에 값으로 남는다). 그 밖은 pointerdown이 놓았다.
      if (this.tool !== 'mark' || f.kind === 'text') return;
    }
    this.input?.commit();
    this.select(null);
    if (f.kind === 'text') {
      void this.editField(f);
      return;
    }
    const current = this.valueOf(f);
    this.setFields([{ field: f, value: f.kind === 'check' ? current !== true : f.on! }]);
  }

  private async editField(f: Field): Promise<void> {
    const pieces = await this.piecesFor(f.page);
    if (this.destroyed) return;
    const [x, y, w, h] = f.rect;
    this.openInput({
      page: f.page, x, y, w, h, size: Math.max(7, Math.min(h * 0.62, 14)), value: String(this.valueOf(f)),
      label: f.alt ?? f.name,
      hint: pickFieldHint([f.alt, leftLabel(pieces, f.rect), f.name]),
      maxLen: f.maxLen,
      field: f,
      put: (history, value) => void history.setValues([{ name: f.name, value, original: f.original }]),
    });
  }

  private openInput(o: {
    page: number; x: number; y: number; w: number; h: number; size: number; value: string; label: string;
    hint: string | null; maxLen?: number; field?: Field; put(history: PdfHistory, value: string): void;
  }): void {
    this.input?.commit();
    const over = this.views[o.page].over;
    const wrap = make('div', 'pdf-input');
    place(wrap, o.x, o.y, o.w);
    const input = make('input', 'pdf-input-box');
    input.value = o.value;
    input.setAttribute('aria-label', o.label);
    input.style.height = calc(o.h);
    input.style.fontSize = calc(o.size);
    if (o.maxLen) input.maxLength = o.maxLen;
    wrap.append(input);
    const suggest = suggestionList(o.hint, (value) => {
      input.value = o.maxLen ? value.slice(0, o.maxLen) : value;
      entry.commit();
      this.container.focus({ preventScroll: true });
    });
    if (suggest) wrap.append(suggest);
    let done = false;
    const close = (): boolean => {
      if (done) return false;
      done = true;
      this.input = null;
      wrap.remove();
      return true;
    };
    const entry: OpenInput = {
      el: input,
      changed: () => input.value !== o.value,
      commit: () => {
        const value = input.value;
        if (!close()) return;
        o.put(this.history, value);
        this.render();
      },
      apply: (history) => o.put(history, input.value),
      cancel: () => {
        if (close()) this.changed();
      },
    };
    this.input = entry;
    input.addEventListener('input', () => {
      this.typed += 1;
      this.changed();
    });
    input.addEventListener('compositionstart', () => (this.composing = true));
    input.addEventListener('compositionend', () => (this.composing = false));
    input.addEventListener('blur', () => {
      this.composing = false;
      entry.commit();
    });
    input.addEventListener('keydown', (e) => {
      if (e.isComposing || e.keyCode === 229) return; // 한글 조합 중의 Enter·Tab은 조합을 끝낸다
      if (e.key === 'Enter') {
        e.preventDefault();
        entry.commit();
        this.container.focus({ preventScroll: true });
      } else if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        entry.cancel();
        this.container.focus({ preventScroll: true });
      } else if (e.key === 'Tab' && o.field) {
        e.preventDefault();
        const texts = this.fields.filter((f) => f.kind === 'text');
        const next = texts[(texts.indexOf(o.field) + (e.shiftKey ? texts.length - 1 : 1)) % texts.length];
        entry.commit();
        next.el.scrollIntoView({ block: 'nearest' });
        void this.editField(next);
      }
    });
    over.append(wrap);
    input.focus({ preventScroll: true });
    this.changed();
  }

  // ── 덮개 다시 그리기 ─────────────────────────
  private render(): void {
    for (const f of this.fields) {
      const value = this.valueOf(f);
      const changed = value !== f.original;
      f.el.classList.toggle('changed', changed);
      if (f.kind === 'text') {
        f.el.textContent = changed ? String(value) : '';
        f.el.style.fontSize = calc(Math.max(7, Math.min(f.rect[3] * 0.62, 14)));
      } else {
        const on = f.kind === 'check' ? value === true : value === f.on;
        // 바뀌지 않은 칸은 쪽 그림의 원래 모양을 그대로 둔다.
        f.el.classList.toggle('on', on && changed);
        f.el.setAttribute('aria-pressed', String(on));
      }
    }
    for (const v of this.views) v.over.querySelectorAll('.pdf-item').forEach((n) => n.remove());
    for (const item of this.history.state.items) this.views[item.page]?.over.append(this.itemElement(item));
    this.changed();
  }

  private urlFor(sign: SignImage): string {
    let url = this.signUrls.get(sign);
    if (!url) {
      url = URL.createObjectURL(new Blob([sign.bytes as BlobPart], { type: signMime(sign) }));
      this.signUrls.set(sign, url);
    }
    return url;
  }

  private itemElement(item: Item): HTMLElement {
    const el = make('div', `pdf-item pdf-${item.kind}`);
    el.dataset.id = String(item.id);
    el.classList.toggle('sel', item.id === this.selected);
    if (item.kind === 'text') {
      place(el, item.x, item.y);
      el.style.fontSize = calc(item.size);
      el.append(make('span', 'pdf-text-t', item.text));
    } else {
      place(el, item.x, item.y, item.w, item.h);
      if (item.kind === 'sign') {
        const img = make('img', '');
        img.alt = item.sign.desc === '도장' ? t('도장') : item.sign.desc === '표시' ? t('표시') : t('서명');
        img.draggable = false;
        img.src = this.urlFor(item.sign);
        el.append(img);
      } else {
        el.setAttribute('aria-label', t('가린 자리'));
      }
    }
    el.append(
      iconButton('close', t('빼기'), () => {
        this.history.remove(item.id);
        this.render();
      }, 'pdf-x'),
      make('span', 'pdf-handle'),
    );
    el.addEventListener('pointerdown', (e) => this.dragItem(e, item, el));
    if (item.kind === 'text') {
      el.addEventListener('dblclick', (e) => {
        e.stopPropagation();
        this.editText(item);
      });
    }
    return el;
  }

  private select(id: number | null): void {
    this.selected = id;
    for (const v of this.views) {
      v.over.querySelectorAll<HTMLElement>('.pdf-item').forEach((n) => n.classList.toggle('sel', Number(n.dataset.id) === id));
    }
  }

  /** 끌어서 옮기거나(오른쪽 아래 손잡이는) 크기를 바꾼다. 한 번 끌기가 되돌리기 한 칸이다. */
  private dragItem(down: PointerEvent, item: Item, el: HTMLElement): void {
    if (down.button !== 0 || (down.target as HTMLElement).closest('.pdf-x')) return;
    down.preventDefault();
    down.stopPropagation();
    this.input?.commit();
    this.select(item.id);
    this.container.focus({ preventScroll: true });
    const resize = (down.target as HTMLElement).classList.contains('pdf-handle');
    const v = this.views[item.page];
    const rect = el.getBoundingClientRect();
    const w = rect.width / this.cssPerPt;
    const h = rect.height / this.cssPerPt;
    let next: { x: number; y: number; w?: number; h?: number; size?: number } | null = null;
    const move = (e: PointerEvent): void => {
      const dx = (e.clientX - down.clientX) / this.cssPerPt;
      const dy = (e.clientY - down.clientY) / this.cssPerPt;
      if (!next && Math.hypot(e.clientX - down.clientX, e.clientY - down.clientY) < 3) return;
      if (!resize) {
        next = { x: Math.min(Math.max(0, item.x + dx), Math.max(0, v.w - w)), y: Math.min(Math.max(0, item.y + dy), Math.max(0, v.h - h)) };
        place(el, next.x, next.y);
        return;
      }
      if (item.kind === 'text') {
        const size = Math.min(72, Math.max(6, item.size * ((h + dy) / Math.max(1, h))));
        next = { x: item.x, y: item.y, size };
        el.style.fontSize = calc(size);
        return;
      }
      let nw = Math.min(Math.max(8, item.w + dx), v.w - item.x);
      let nh = item.kind === 'sign' ? (nw * item.h) / item.w : Math.min(Math.max(8, item.h + dy), v.h - item.y);
      if (nh > v.h - item.y) {
        nh = v.h - item.y;
        nw = (nh * item.w) / item.h;
      }
      next = { x: item.x, y: item.y, w: nw, h: nh };
      place(el, item.x, item.y, nw, nh);
    };
    this.pressing = true;
    const up = (): void => {
      this.pressing = false;
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
      if (!next || this.destroyed) return;
      this.history.update(item.id, next);
      this.render();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
  }

  private onKey(e: KeyboardEvent): void {
    if ((e.target as HTMLElement).closest('input')) return;
    if (e.key === 'Escape') {
      if (this.findBar) this.closeFind();
      else this.setTool('select');
      return;
    }
    const item = this.history.state.items.find((i) => i.id === this.selected);
    if (!item) return;
    const step = e.shiftKey ? 10 : 1;
    const arrows: Record<string, [number, number]> = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] };
    if (e.key === 'Delete' || e.key === 'Backspace') this.history.remove(item.id);
    else if (e.key === 'Enter' && item.kind === 'text') {
      e.preventDefault();
      this.editText(item);
      return;
    } else if (arrows[e.key]) {
      this.history.update(item.id, { x: Math.max(0, item.x + arrows[e.key][0]), y: Math.max(0, item.y + arrows[e.key][1]) });
    } else return;
    e.preventDefault();
    this.render();
  }

  // ── 한 번에 채우기 ───────────────────────────
  /** 빈 글자 칸 가운데 라벨을 알아본 것들. */
  async fillSlots(): Promise<PdfFillSlot[]> {
    this.input?.commit();
    const infos: PdfFieldInfo[] = [];
    for (const f of this.fields) {
      const pieces = f.kind === 'text' ? await this.piecesFor(f.page) : [];
      infos.push({
        name: f.name,
        alt: f.alt ?? undefined,
        left: f.kind === 'text' ? (leftLabel(pieces, f.rect) ?? undefined) : undefined,
        above: f.kind === 'text' ? (aboveLabel(pieces, f.rect) ?? undefined) : undefined,
        page: f.page,
        kind: f.kind === 'text' ? 'text' : 'other',
        empty: f.kind === 'text' && this.valueOf(f) === '',
      });
    }
    return findPdfSlots(infos);
  }

  fill(values: { fieldName: string; value: string }[]): void {
    const changes = [];
    for (const v of values) {
      const field = this.fields.find((f) => f.name === v.fieldName && f.kind === 'text');
      if (field) changes.push({ field, value: field.maxLen ? v.value.slice(0, field.maxLen) : v.value });
    }
    this.setFields(changes);
  }

  get hasFields(): boolean {
    return this.fields.length > 0;
  }

  // ── 저장 ─────────────────────────────────────
  get encrypted(): boolean {
    return this.password !== undefined;
  }

  get documentPassword(): string | undefined {
    return this.password;
  }

  /** 지금 상태를 쓰면 원본의 전자 서명이 깨지고, 아직 승낙을 받지 않았는가. 고친 것이 없으면 원본 그대로라 아니다. */
  async breaksSignature(): Promise<boolean> {
    this.input?.commit();
    // 되살린 내용은 더한 것이 없어 보여도 원본을 다시 쓴다.
    if (this.signatureAccepted || (this.history.pristine && !this.recovered)) return false;
    const done = this.busy(t('저장하는 중'));
    try {
      return await hasDigitalSignature(this.base);
    } finally {
      done();
    }
  }

  /** 서명이 깨지는 것을 알고 저장하기로 했다. 이 탭에서는 다시 묻지 않는다. */
  acceptSignatureLoss(): void {
    this.signatureAccepted = true;
  }

  async exportBytes(name?: string): Promise<Uint8Array> {
    if (name !== undefined && !/\.pdf$/i.test(name)) throw new Error('format-mismatch');
    if (!this.pdf) throw new Error('unsupported');
    this.input?.commit();
    const rev = this.history.rev;
    let bytes: Uint8Array;
    if (this.history.pristine) {
      bytes = this.base.slice(); // 더한 것이 없으면 원본을 다시 쓰지 않는다
    } else {
      const done = this.busy(t('저장하는 중'));
      try {
        const res = await this.build(this.history.state);
        bytes = res.bytes;
        const problems: string[] = [];
        if (res.missingChars.length) problems.push(tx('이 글자는 PDF에 넣을 수 없어 빠졌습니다: {chars}', { chars: res.missingChars.slice(0, 10).join('') }));
        if (res.failed.length) problems.push(t('일부 칸은 넣지 못했습니다'));
        if (problems.length) notice(problems.join(' · '));
      } finally {
        done();
      }
    }
    this.savedBytes.set(bytes, rev);
    return bytes;
  }

  private build(state: PdfHistory['state']): ReturnType<typeof buildPdf> {
    const pdf = this.pdf!;
    return buildPdf({
      base: this.base,
      password: this.password,
      state,
      kinds: this.kinds,
      page: async (i) => {
        const page = await pdf.getPage(i + 1);
        return { rotate: page.rotate, viewport: page.getViewport({ scale: 1 }) };
      },
      font: async (kind) => new Uint8Array(await (await fetch(FONT_URL[kind])).arrayBuffer()),
      locale: currentLang(),
    });
  }

  // ── 임시 보관 ────────────────────────────────
  draftSeq(): string {
    return `${this.history.rev}:${this.typed}`;
  }

  draftBusy(): boolean {
    return !this.pdf || this.composing || this.pressing;
  }

  /** 적던 입력 칸을 닫지 않고, 알림·진행 표시 없이 뜬다. 암호 문서는 같은 암호로 잠긴다. */
  async draftBytes(): Promise<Uint8Array> {
    if (!this.pdf) throw new Error('unsupported');
    let history = this.history;
    if (this.input?.changed()) {
      history = history.fork();
      this.input.apply(history);
    }
    return history.pristine ? this.base.slice() : (await this.build(history.state)).bytes;
  }

  holdDirty(): void {
    this.recovered = true;
    this.history.hold();
    this.wasDirty = false;
    this.changed();
  }

  get sealed(): boolean {
    return this.password !== undefined;
  }

  /** 인쇄에 넘길 바이트. 암호 문서는 푼 것(OS 인쇄가 암호를 모른다). */
  async printBytes(): Promise<Uint8Array> {
    const bytes = await this.exportBytes();
    if (this.password === undefined) return bytes;
    const { unlockPdf } = await import('../../../mobile/src/pdf-lock');
    return unlockPdf(bytes, this.password);
  }

  isDirty(): boolean {
    return this.history.dirty || (this.input?.changed() ?? false);
  }

  onDirty(cb: () => void): void {
    this.dirtyCb = cb;
  }

  markSaved(saved: Uint8Array): void {
    const rev = this.savedBytes.get(saved);
    if (rev !== undefined) this.history.markSaved(rev);
    this.wasDirty = !this.isDirty(); // 다음 changed()가 반드시 알리게 한다
    this.changed();
  }

  get canUndo(): boolean {
    return this.history.canUndo;
  }
  get canRedo(): boolean {
    return this.history.canRedo;
  }

  undo(): void {
    // 글자를 적는 중이면 그 칸의 글자를 되돌린다.
    if (this.input && document.activeElement === this.input.el) {
      document.execCommand('undo');
      return;
    }
    if (this.history.undo()) this.render();
  }

  redo(): void {
    if (this.input && document.activeElement === this.input.el) {
      document.execCommand('redo');
      return;
    }
    if (this.history.redo()) this.render();
  }

  // ── 명령·찾기 ────────────────────────────────
  exec(command: EditorCommand): void {
    switch (command) {
      case 'find':
        this.openFind();
        break;
      case 'zoom-in':
        this.setZoom(this.zoomLevel * 1.2);
        break;
      case 'zoom-out':
        this.setZoom(this.zoomLevel / 1.2);
        break;
      case 'zoom-actual':
        this.setZoom(1);
        break;
      case 'zoom-fit':
        this.fit = true;
        this.applyScale();
        break;
      default:
        break;
    }
  }

  private openFind(): void {
    if (this.findBar) {
      this.findBar.querySelector('input')!.select();
      this.findBar.querySelector('input')!.focus();
      return;
    }
    const bar = make('div', 'pdf-find');
    bar.setAttribute('role', 'search');
    const input = make('input', 'pdf-find-input');
    input.type = 'search';
    input.placeholder = t('문서에서 찾기');
    input.setAttribute('aria-label', t('문서에서 찾기'));
    const count = make('span', 'pdf-find-count');
    count.setAttribute('aria-live', 'polite');
    this.findCount = count;
    let timer = 0;
    input.addEventListener('input', () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void this.find(input.value), 200);
    });
    input.addEventListener('keydown', (e) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === 'Enter') {
        e.preventDefault();
        this.step(e.shiftKey ? -1 : 1);
      } else if (e.key === 'Escape') {
        e.preventDefault();
        this.closeFind();
      }
    });
    bar.append(
      input,
      count,
      iconButton('up', t('이전'), () => this.step(-1)),
      iconButton('down', t('다음'), () => this.step(1)),
      iconButton('close', t('닫기'), () => this.closeFind()),
    );
    this.findBar = bar;
    this.container.prepend(bar);
    input.focus();
  }

  private async find(query: string): Promise<void> {
    const seq = ++this.findSeq;
    const pdf = this.pdf;
    if (!pdf) return;
    const done = this.busy(t('찾는 중'));
    try {
      const hits = query.trim() ? await searchPdf(pdf, query) : [];
      if (seq !== this.findSeq) return;
      this.findHits = hits;
      // 보고 있는 쪽부터 센다.
      const first = hits.findIndex((h) => h.page >= this.page - 1);
      this.findIndex = hits.length ? Math.max(0, first) : -1;
      this.paintHits();
      if (this.findCount) this.findCount.textContent = !query.trim() ? '' : hits.length ? `${this.findIndex + 1} / ${hits.length}` : t('없음');
    } finally {
      done();
    }
  }

  private step(by: number): void {
    const n = this.findHits.length;
    if (!n) return;
    this.findIndex = (this.findIndex + by + n) % n;
    if (this.findCount) this.findCount.textContent = `${this.findIndex + 1} / ${n}`;
    this.paintHits();
  }

  private paintHits(): void {
    for (const v of this.views) v.hits.replaceChildren();
    this.findHits.forEach((hit, i) => {
      for (const r of hit.rects) {
        const el = make('div', i === this.findIndex ? 'pdf-hit on' : 'pdf-hit');
        place(el, r.x, r.y, r.w, r.h);
        this.views[hit.page]?.hits.append(el);
        if (i === this.findIndex) el.scrollIntoView({ block: 'center', inline: 'nearest' });
      }
    });
  }

  private closeFind(): void {
    this.findSeq += 1;
    this.findHits = [];
    this.findIndex = -1;
    this.findBar?.remove();
    this.findBar = null;
    this.findCount = null;
    this.paintHits();
    this.container.focus({ preventScroll: true });
  }

  focus(): void {
    this.container.focus({ preventScroll: true });
  }

  destroy(): void {
    this.destroyed = true;
    this.offAway();
    this.abortPassword?.();
    this.input?.cancel();
    this.observer?.disconnect();
    this.resizer?.disconnect();
    this.views.forEach((_, i) => this.drop(i));
    for (const url of this.signUrls.values()) URL.revokeObjectURL(url);
    void this.task?.destroy().catch(() => {});
    this.task = null;
    this.pdf = null;
    this.container.remove();
  }
}

function release(canvas: HTMLCanvasElement | null): void {
  if (!canvas) return;
  canvas.width = canvas.height = 0;
  canvas.remove();
}
