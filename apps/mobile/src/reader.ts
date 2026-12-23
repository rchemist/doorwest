// 읽기 모드: 문서를 쪽 대신 폰 폭에 맞게 흘려 보여 주는 읽기 전용 화면. 문서를 바꾸지 않는다.
// 형식별 구조 뽑기는 소스(ReadSource)가 맡는다: HWP·HWPX = reader-hwp.ts, DOCX = reader-docx.ts, PDF(베타) = reader-pdf.ts.
// 읽기 모델·HTML은 reader-model.ts. 이 화면은 어느 형식인지 모른다.
// - 첫 화면: 지금 보던 쪽의 첫 문단부터 한 덩어리(CHUNK 문단)만 바로 그리고, 나머지(뒤쪽 → 앞쪽)는 한가할 때 덩어리로 이어 붙인다.
//   긴 문서(100쪽대)도 첫 화면이 바로 뜬다. 앞쪽 덩어리를 위에 붙일 때는 보던 자리를 지키도록 스크롤을 보정한다.
// - 자리 유지: 블록마다 문단 순번(data-ord)이 달려 있어, 읽던 맨 위 블록 → 쪽 번호로 쪽 보기에 돌려준다.
// - 읽어 주기: reader-speak.ts. 글자 크기·쪽 보기 전환·닫기·앱이 뒤로 가면 멈춘다.
// - 글자 크기는 6단계(16~34px), 고른 단계를 기억한다. 바꿔도 보던 문단이 제자리에 있게 맞춘다.
import { blocksRender, clampSizeIdx, READ_SIZES, READ_SIZE_DEFAULT } from './reader-model.ts';
import { t } from './i18n.ts';
import { setupVoice } from './reader-speak.ts';
import { speechProbe } from './speech.ts';
import type { ReadSource } from './reader-model.ts';

export type ReaderCtx = {
  /** 지금 열린 문서의 읽기 소스. 읽을 수 없으면(안내는 여기서 하고) null. 그림 주소는 makeUrl로 만들고 소스가 거둔다. */
  openSource: (makeUrl: (mime: string, data: Uint8Array) => string) => Promise<ReadSource | null>;
  /** 쪽 보기에서 지금 보던 쪽(0부터) */
  currentPage: () => number;
  /** 쪽 보기로 돌아가 그 쪽 위로 옮긴다 */
  showPage: (page: number) => void;
  /** 읽기 화면을 띄우기 직전에 거둘 것들(찾기 막대 등) */
  beforeOpen: () => void;
  /** 열림·닫힘이 바뀌면(머리글 읽기 단추의 눌림 표시를 맞춘다) */
  onToggle?: () => void;
  toast: (msg: string) => void;
  store: { get: (k: string) => string | null; set: (k: string, v: string) => void };
};

export type Reader = {
  open: () => Promise<void>;
  /** toPage=true면 읽던 자리의 쪽으로 쪽 보기를 옮긴다. */
  close: (toPage?: boolean) => void;
  isOpen: () => boolean;
};

const SIZE_KEY = 'dw.readSize';
const CHUNK = 16; // 한 덩어리의 문단 수(표가 큰 문서에서도 한 덩어리가 짧게 끝나도록 작게)
const SLIVER = 28; // 맨 위에 이만큼(px)도 안 보이는 블록은 "읽는 중"으로 치지 않는다
const SCROLL_QUIET = 160; // 스크롤이 이만큼(ms) 가만할 때만 위쪽 덩어리를 붙인다(보정이 손가락과 다투지 않게)

const idle = (fn: () => void) => { const w = window as unknown as { requestIdleCallback?: (f: () => void, o?: { timeout: number }) => void }; if (w.requestIdleCallback) w.requestIdleCallback(fn, { timeout: 200 }); else setTimeout(fn, 0); };

export function setupReader(ctx: ReaderCtx): Reader {
  const viewer = document.getElementById('viewer') as HTMLElement;
  const root = document.createElement('div');
  root.id = 'reader';
  root.className = 'reader';
  root.hidden = true;
  root.innerHTML = `
    <div class="rd-bar" role="toolbar" aria-label="${t("읽기 도구")}">
      <button type="button" class="rd-btn" data-act="smaller"><span aria-hidden="true">${t("가-")}</span></button>
      <button type="button" class="rd-btn" data-act="bigger"><span aria-hidden="true">${t("가+")}</span></button>
      <span class="rd-step" aria-hidden="true"></span>
    </div>
    <div class="rd-note" role="note" hidden>
      <svg class="rd-note-ic" viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="8.25" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M10 9v5" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/><circle cx="10" cy="6.2" r="1.05" fill="currentColor"/></svg>
      <p class="rd-note-txt"></p>
      <button type="button" class="rd-note-x" aria-label="${t("안내 닫기")}"><svg viewBox="0 0 20 20" aria-hidden="true"><path d="M5.5 5.5l9 9M14.5 5.5l-9 9" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg></button>
    </div>
    <div class="rd-scroll" tabindex="-1" aria-label="${t("문서 읽기 화면")}">
      <div class="rd-col"></div>
      <p class="rd-status" role="status" aria-live="polite"></p>
    </div>`;
  viewer.appendChild(root);
  const scroll = root.querySelector<HTMLElement>('.rd-scroll')!;
  const col = root.querySelector<HTMLElement>('.rd-col')!;
  const noteEl = root.querySelector<HTMLElement>('.rd-note')!;
  const noteTxt = root.querySelector<HTMLElement>('.rd-note-txt')!;
  // 닫은 안내는 이 기기에서 다시 띄우지 않는다(문구가 바뀌면 다시 보인다). 저장이 막혀도 이번 화면에서는 닫힌다.
  const NOTE_KEY = 'dw.reader.noteClosed';
  const noteClosed = (note: string): boolean => { try { return localStorage.getItem(NOTE_KEY) === note; } catch { return false; } };
  root.querySelector('.rd-note-x')!.addEventListener('click', () => {
    try { localStorage.setItem(NOTE_KEY, noteTxt.textContent ?? ''); } catch { /* 저장 막힘 */ }
    noteEl.hidden = true;
  });
  const statusEl = root.querySelector<HTMLElement>('.rd-status')!;
  const stepEl = root.querySelector<HTMLElement>('.rd-step')!;
  const smaller = root.querySelector<HTMLButtonElement>('[data-act="smaller"]')!;
  const bigger = root.querySelector<HTMLButtonElement>('[data-act="bigger"]')!;
  const bar = root.querySelector<HTMLElement>('.rd-bar')!;
  const biggerBtn = root.querySelector<HTMLButtonElement>('[data-act="bigger"]')!;



  let src: ReadSource | null = null;
  let opening = false;
  let token = 0; // 열 때마다 올려, 지난 열기의 덩어리 이어 붙이기를 멈춘다
  let sizeIdx = clampSizeIdx(Number(ctx.store.get(SIZE_KEY) ?? READ_SIZE_DEFAULT));
  let lastScroll = 0;
  let moreAfter = () => false; // 뒤쪽에 아직 안 그린 덩어리가 남았는가(읽어 주기가 끝에서 기다릴지 정한다)
  scroll.addEventListener('scroll', () => { lastScroll = performance.now(); }, { passive: true });

  const makeUrl = (mime: string, data: Uint8Array) => URL.createObjectURL(new Blob([data as BlobPart], { type: mime }));

  // 맨 위에 보이는 블록(문단 순번 달린 것)과 그 위쪽 간격. 못 찾으면 null.
  function topBlock(): { el: HTMLElement; off: number } | null {
    let sliver: { el: HTMLElement; off: number } | undefined;
    const r = scroll.getBoundingClientRect();
    const x = r.left + r.width / 2;
    for (const dy of [4, 20, 44, 80, 130]) {
      const el = document.elementFromPoint(x, r.top + dy)?.closest<HTMLElement>('[data-ord]');
      if (!el || !root.contains(el)) continue;
      const hit = { el, off: el.getBoundingClientRect().top - r.top };
      if (el.getBoundingClientRect().bottom - r.top >= SLIVER) return hit;
      sliver ??= hit; // 앞 문단의 끝자락만 보이면 그 아래 블록을 맨 위로 본다(없으면 끝자락이라도)
    }
    return sliver ?? null;
  }

  const voice = setupVoice({ root, bar: root.querySelector<HTMLElement>('.rd-bar')!, scroll, col, topBlock, more: () => moreAfter(), toast: ctx.toast, store: ctx.store });
  void speechProbe().then(() => voice.sync()); // iOS는 명령에 물어야 읽어 줄 수 있는지 안다
  // 앱이 뒤로 가면 읽기를 멈춘다(백그라운드 오디오는 쓰지 않는다)
  document.addEventListener('visibilitychange', () => { if (document.hidden) voice.stop(); });
  window.addEventListener('pagehide', () => voice.stop());

  function applySize() {
    root.style.setProperty('--rd-size', `${READ_SIZES[sizeIdx]}px`);
    stepEl.textContent = `${sizeIdx + 1}/${READ_SIZES.length}`;
    smaller.disabled = sizeIdx === 0;
    bigger.disabled = sizeIdx === READ_SIZES.length - 1;
    smaller.setAttribute('aria-label', t("글자 작게, 지금 {now}단계 중 {total}단계", { now: sizeIdx + 1, total: READ_SIZES.length }));
    bigger.setAttribute('aria-label', t("글자 크게, 지금 {now}단계 중 {total}단계", { now: sizeIdx + 1, total: READ_SIZES.length }));
  }
  function setSize(i: number) {
    const next = clampSizeIdx(i);
    if (next === sizeIdx) return;
    voice.stop(); // 글자 크기가 바뀌면 읽던 자리가 달라지므로 멈춘다
    const a = topBlock(); // 크기가 바뀌어도 읽던 블록이 같은 높이에 있게 한다
    sizeIdx = next;
    ctx.store.set(SIZE_KEY, String(next));
    applySize();
    if (a) scroll.scrollTop += a.el.getBoundingClientRect().top - scroll.getBoundingClientRect().top - a.off;
  }

  function chunkEl(from: number, to: number, html: string): HTMLElement {
    const el = document.createElement('div');
    el.className = 'rd-chunk';
    el.dataset.from = String(from);
    el.dataset.to = String(to);
    el.innerHTML = html;
    return el;
  }

  // 한 덩어리를 뽑아 그린다. 뒤쪽이면 끝에, 앞쪽이면 맨 앞에 붙이고 보던 자리를 지킨다.
  async function put(from: number, to: number, where: 'start' | 'after' | 'before', mine: number): Promise<void> {
    if (!src) return;
    const { html, say } = blocksRender(await src.extract(from, to));
    if (mine !== token) return; // 기다리는 사이 닫히거나 다른 문서로 바뀌었다
    const el = chunkEl(from, to, html);
    if (where === 'before') {
      // 보던 맨 위 블록이 같은 자리에 있게 한다(내용이 화면보다 짧을 때도 맞도록 높이 차 대신 그 블록의 움직임을 잰다)
      const anchor = col.querySelector<HTMLElement>('[data-ord]');
      const y0 = anchor?.getBoundingClientRect().top ?? 0;
      const h0 = scroll.scrollHeight;
      col.insertBefore(el, col.firstChild);
      scroll.scrollTop += anchor ? anchor.getBoundingClientRect().top - y0 : scroll.scrollHeight - h0;
    } else col.appendChild(el);
    voice.register(el, say);
  }

  async function open() {
    if (opening) return;
    opening = true;
    try {
      ctx.beforeOpen();
      close(false);
      const mine = ++token;
      const made = await ctx.openSource(makeUrl);
      if (mine !== token) { made?.dispose(); return; }
      if (!made) return;
      if (made.count === 0) { ctx.toast(t("읽을 내용이 없어요")); made.dispose(); return; }
      src = made;
      const total = made.count;
      const chunk = made.chunk ?? CHUNK;
      const start = made.ordOfPage(ctx.currentPage());
      applySize();
      noteTxt.textContent = made.note ?? '';
      noteEl.hidden = !made.note || noteClosed(made.note);
      root.hidden = false;
      voice.sync();
      document.body.classList.add('reading');
      col.replaceChildren();
      scroll.scrollTop = 0;

      // 첫 화면: 시작 순번부터 글이 나오는 첫 덩어리까지 바로
      let next = start;
      do {
        const to = Math.min(total, next + chunk);
        await put(next, to, next === start ? 'start' : 'after', mine);
        if (mine !== token) return;
        next = to;
      } while (!col.querySelector('[data-ord]') && next < total);
      let prev = start;
      moreAfter = () => next < total;
      scroll.focus({ preventScroll: true });

      const pending = () => (total - next) + prev;
      const say = () => {
        const left = pending();
        statusEl.textContent = left > 0 ? t("나머지를 불러오는 중 {pct}%", { pct: Math.round(((total - left) / total) * 100) }) : (col.querySelector('[data-ord]') ? '' : t("읽을 글이 없어요"));
      };
      say();
      // 나머지: 뒤쪽 덩어리 → 앞쪽 덩어리(앞쪽은 스크롤이 가만할 때만)
      const step = async () => {
        if (mine !== token || !src) return;
        if (next < total) {
          const to = Math.min(total, next + chunk);
          await put(next, to, 'after', mine);
          if (mine !== token) return;
          next = to;
          voice.added(); // 끝에서 기다리던 읽어 주기를 잇는다
        } else if (prev > 0) {
          if (performance.now() - lastScroll < SCROLL_QUIET) { setTimeout(step, SCROLL_QUIET); return; }
          const from = Math.max(0, prev - chunk);
          await put(from, prev, 'before', mine);
          if (mine !== token) return;
          prev = from;
        }
        say();
        if (pending() > 0) idle(step);
      };
      if (pending() > 0) idle(step);
    } finally {
      opening = false;
      ctx.onToggle?.();
    }
  }

  function close(toPage = true) {
    if (root.hidden) return;
    let page: number | null = null;
    if (toPage && src) {
      const top = topBlock();
      if (top) page = src.pageOf(Number(top.el.dataset.ord));
    }
    token++;
    voice.stop();
    moreAfter = () => false;
    root.hidden = true;
    document.body.classList.remove('reading');
    col.replaceChildren();
    statusEl.textContent = '';
    noteEl.hidden = true;
    src?.dispose();
    src = null;
    if (page != null) ctx.showPage(page);
    ctx.onToggle?.();
  }

  smaller.addEventListener('click', () => setSize(sizeIdx - 1));
  bigger.addEventListener('click', () => setSize(sizeIdx + 1));

  return { open, close, isOpen: () => !root.hidden };
}
