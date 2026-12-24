// PDF 탭의 쪽 목록. 보이는 칸만 작은 그림으로 그린다.
import { t, tx } from '../i18n';
import type { Tab } from '../tabs';
import { PdfEditor } from './pdf-editor';

export class PdfPageList {
  readonly element = document.createElement('aside');
  private readonly list = document.createElement('div');
  private editor: PdfEditor | null = null;
  private off: (() => void) | null = null;
  private observer: IntersectionObserver;

  constructor() {
    this.element.className = 'pdf-thumbs';
    this.element.hidden = true;
    const title = document.createElement('div');
    title.className = 'side-title';
    title.textContent = t('쪽');
    this.list.className = 'thumb-list';
    this.element.append(title, this.list);
    this.observer = new IntersectionObserver((entries) => {
      for (const e of entries) {
        const box = e.target as HTMLElement;
        const editor = this.editor;
        if (!e.isIntersecting || box.dataset.done || !editor) continue;
        box.dataset.done = '1';
        void editor
          .renderThumb(Number(box.dataset.page) - 1, 168)
          .then((canvas) => canvas && this.editor === editor && box.replaceChildren(canvas))
          .catch(() => delete box.dataset.done);
      }
    }, { root: this.element, rootMargin: '200px 0px' });
  }

  setTab(tab: Tab | null): void {
    const editor = tab?.editor instanceof PdfEditor ? tab.editor : null;
    this.element.hidden = !editor;
    if (!editor || (editor === this.editor && this.list.childElementCount === editor.pageCount)) return;
    this.off?.();
    this.observer.disconnect();
    this.list.replaceChildren();
    this.editor = editor;
    this.off = editor.onVisiblePageChanged((page) => this.mark(page));
    for (let n = 1; n <= editor.pageCount; n++) {
      const wrap = document.createElement('div');
      wrap.className = 'thumb-wrap';
      const box = document.createElement('button');
      box.type = 'button';
      box.className = 'thumb';
      box.dataset.page = String(n);
      box.setAttribute('aria-label', tx('{n}쪽', { n }));
      box.addEventListener('click', () => editor.gotoPage(n));
      const cap = document.createElement('span');
      cap.className = 'thumb-cap';
      cap.textContent = String(n);
      wrap.append(box, cap);
      this.list.append(wrap);
      this.observer.observe(box);
    }
    this.mark(editor.visiblePage);
  }

  private mark(page: number): void {
    for (const box of this.list.querySelectorAll<HTMLElement>('.thumb')) {
      const on = Number(box.dataset.page) === page;
      box.classList.toggle('on', on);
      if (on) box.scrollIntoView({ block: 'nearest' });
    }
  }
}
