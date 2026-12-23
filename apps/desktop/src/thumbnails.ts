// 왼쪽 쪽 목록(목업 Main.dc.html): HWP 탭의 쪽 미리보기 + 번호.
// 미리보기는 studio getPageSvg(fastPreview)로 그리며, 실패하면 번호 상자로
// 대신 그린다. 쪽을 누르면 그 쪽으로 이동하고(page-nav-v1), 편집 화면을
// 스크롤하면 보이는 쪽을 따라 강조와 목록 스크롤이 움직인다.
import type { HwpEditor } from './hwp-editor';
import { pageSvgStudio } from './hwp-sdk';
import { t, tx } from './i18n';
import type { Tab } from './tabs';

export class Thumbnails {
  readonly element: HTMLElement;
  private listEl: HTMLElement;
  private titleEl: HTMLElement;
  private tab: Tab | null = null;
  private pages: number[] = [];
  private token = 0;
  private offPage: (() => void) | null = null;
  private offContent: (() => void) | null = null;
  private staleTimer: ReturnType<typeof setTimeout> | null = null;
  /** 지금 채우고 있는 token(같은 token으로 두 번 돌지 않게). */
  private fillingToken = -1;
  /** 쪽 목록에서 보이는(또는 곧 보일) 상자. 미리보기는 이것만 렌더한다. */
  private inView = new Set<HTMLElement>();
  private observer: IntersectionObserver;
  private lastEditor: HwpEditor | null = null;

  constructor() {
    this.element = document.createElement('aside');
    this.element.id = 'thumbs';
    this.titleEl = document.createElement('div');
    this.titleEl.className = 'side-title';
    this.listEl = document.createElement('div');
    this.listEl.className = 'thumb-list';
    this.titleEl.textContent = t('쪽');
    this.element.append(this.titleEl, this.listEl);
    // 미리보기 렌더는 편집기와 같은 스레드에서 돌므로 보이는 칸만 그린다(큰 문서에서
    // 71쪽을 한꺼번에 그리면 스크롤·입력이 끊긴다). 목록을 스크롤하면 이어 그린다.
    this.observer = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const el = e.target as HTMLElement;
          if (e.isIntersecting) this.inView.add(el);
          else this.inView.delete(el);
        }
        const editor = this.lastEditor;
        if (editor && this.tab?.editor === editor) void this.fillPreviews(editor, this.token, editor.visiblePage ?? 1);
      },
      { root: this.element, rootMargin: '240px 0px' },
    );
    this.setTab(null);
  }

  setTab(tab: Tab | null): void {
    this.offPage?.();
    this.offPage = null;
    this.offContent?.();
    this.offContent = null;
    if (this.staleTimer) clearTimeout(this.staleTimer);
    this.staleTimer = null;
    this.tab = tab;
    this.token += 1;
    // 다른 탭의 미리보기가 남지 않게 상자를 새로 만든다(쪽 수가 같아도).
    this.pages = [];
    const editor = tab?.editor as HwpEditor | undefined;
    const isHwp = tab !== undefined && tab !== null && typeof editor?.readShellState === 'function';
    this.element.hidden = !isHwp;
    if (!isHwp || !tab || !editor) return;
    // 편집 화면을 스크롤하면 보이는 쪽을 따라 강조를 옮긴다. 쪽 수가 바뀌면 다시 그린다.
    this.offPage = editor.onVisiblePageChanged((page, pageCount) => {
      if (this.tab !== tab) return;
      if (pageCount !== this.pages.length) void this.render(editor, this.token);
      else this.markCurrent(page, true);
    });
    // 내용이 바뀌면 그린 미리보기를 낡은 것으로 표시하고 보이는 쪽부터 다시 그린다.
    // 옛 그림은 새 그림이 올 때까지 둔다(깜빡임 방지). 입력이 이어지면 몰아서 한 번.
    this.offContent = editor.onContentChanged(() => {
      if (this.tab !== tab) return;
      if (this.staleTimer) clearTimeout(this.staleTimer);
      this.staleTimer = setTimeout(() => {
        this.staleTimer = null;
        if (this.tab !== tab) return;
        this.listEl.querySelectorAll<HTMLElement>('.thumb').forEach((el) => delete el.dataset.done);
        void this.render(editor, this.token);
      }, 600);
    });
    void this.render(editor, this.token);
  }

  /** 현재 쪽 강조. follow면 목록을 스크롤해 그 쪽이 보이게 한다. */
  private markCurrent(page: number, follow: boolean): void {
    let current: HTMLElement | null = null;
    this.listEl.querySelectorAll('.thumb').forEach((el) => {
      const on = Number((el as HTMLElement).dataset.page) === page;
      el.classList.toggle('on', on);
      if (on) {
        el.setAttribute('aria-current', 'page');
        current = el as HTMLElement;
      } else {
        el.removeAttribute('aria-current');
      }
    });
    if (follow && current) (current as HTMLElement).scrollIntoView({ block: 'nearest' });
  }

  /** 내용·선택이 바뀌면 미리보기와 현재 쪽을 다시 읽는다. */
  refresh(): void {
    const editor = this.tab?.editor as HwpEditor | undefined;
    if (!editor || typeof editor.readShellState !== 'function') return;
    void this.render(editor, this.token);
  }

  private async render(editor: HwpEditor, token: number): Promise<void> {
    let shell;
    try {
      shell = await editor.readShellState();
    } catch {
      return;
    }
    if (token !== this.token) return;
    const pageCount = shell.pageCount ?? 0;
    // 강조는 화면에 보이는 쪽을 따른다(캐럿 쪽은 보이는 쪽을 모를 때만).
    const cur = editor.visiblePage ?? shell.page ?? 1;
    this.titleEl.textContent = t('쪽');
    if (pageCount <= 0) {
      this.listEl.replaceChildren();
      this.observer.disconnect();
      this.inView.clear();
      this.pages = [];
      return;
    }
    // 쪽 수가 바뀌었을 때만 상자를 다시 만든다(깜빡임 방지).
    if (this.pages.length !== pageCount) {
      this.pages = Array.from({ length: pageCount }, (_, i) => i + 1);
      this.listEl.replaceChildren();
      this.pages.forEach((p) => {
        const wrap = document.createElement('div');
        wrap.className = 'thumb-wrap';
        const box = document.createElement('button');
        box.className = 'thumb';
        box.type = 'button';
        box.title = tx('{n}쪽', { n: p });
        box.setAttribute('aria-label', tx('{n}쪽', { n: p }));
        box.dataset.page = String(p);
        const num = document.createElement('span');
        num.className = 'thumb-cap';
        num.textContent = String(p);
        box.addEventListener('click', () => {
          this.markCurrent(p, false);
          void editor.gotoPage(p);
        });
        wrap.append(box, num);
        this.listEl.append(wrap);
        this.observer.observe(box);
      });
    }
    // 아직 못 채운 미리보기를 채운다. 탭이 바뀌어 멈췄던 채우기도 여기서 이어 간다.
    void this.fillPreviews(editor, token, cur);
    this.markCurrent(cur, false);
  }

  /**
   * 미리보기를 한 장씩 채운다(한꺼번에 부르지 않는다). 지금 보이는 쪽에 가까운
   * 것부터 채우고, 읽지 못한 쪽은 번호 상자로 둔다.
   */
  private async fillPreviews(editor: HwpEditor, token: number, near: number): Promise<void> {
    this.lastEditor = editor;
    const studio = editor.studioInstance;
    if (!studio || this.fillingToken === token) return;
    this.fillingToken = token;
    try {
      for (;;) {
        if (token !== this.token) return;
        const pending = [...this.inView].filter((b) => b.dataset.done !== '1' && b.isConnected);
        if (pending.length === 0) return;
        const focus = editor.visiblePage ?? near;
        pending.sort(
          (a, b) => Math.abs(Number(a.dataset.page) - focus) - Math.abs(Number(b.dataset.page) - focus),
        );
        const box = pending[0];
        box.dataset.done = '1';
        const svgText = await pageSvgStudio(studio, Number(box.dataset.page ?? '1') - 1);
        if (token !== this.token) {
          delete box.dataset.done; // 다음 채우기가 다시 읽는다.
          return;
        }
        // 한 장마다 쉬어 편집기 입력·스크롤이 먼저 처리되게 한다.
        await new Promise((r) => setTimeout(r, 30));
        if (!svgText) continue;
        const encoded = encodeURIComponent(svgText).replace(/'/g, '%27').replace(/\(/g, '%28').replace(/\)/g, '%29');
        const img = document.createElement('img');
        img.alt = '';
        img.draggable = false;
        img.src = `data:image/svg+xml;charset=utf-8,${encoded}`;
        box.replaceChildren(img);
      }
    } finally {
      if (this.fillingToken === token) this.fillingToken = -1;
    }
  }
}
