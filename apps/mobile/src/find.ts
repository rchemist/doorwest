// 찾기·바꾸기: 문서에서 글자를 찾아 쪽 위에 하이라이트를 얹는다.
// 상단 막대 아래에 고정된 찾기 막대(시트가 아니다)를 띄우고, 히트 사각형은
// 엔진의 searchAllText → getSelectionRects*(쪽 인덱스와 줄별 사각형)로 얻어
// .page 위에 화면 배율(zoom.ts getScale)로 곱해 절대 위치 div로 놓는다. 편집 화면의 입력 칸보다 아래
// 계층(z-index 1)이고 포인터 이벤트를 막지 않으므로 읽기·고치기 양쪽에서 함께 쓴다.
// 바꾸기 칸은 고치기 모드(HWP·HWPX, 고칠 수 있는 Office)에서만 펼친다. 엔진의 replaceText는 위치로
// 바꾸고 검색어를 다시 확인하지 않으므로, 바꾸기 전에 히트 자리의 글자를 다시 읽어
// 검색어와 같은지 본다(문서가 바뀌어 히트가 밀렸을 때 엉뚱한 자리를 바꾸지 않게).
// 표 셀 히트는 replaceText로는 못 바꾸고(엔진이 조용히 무시한다) 셀 전용
// replaceTextInCellDeferredPagination을 쓴다. 모두 바꾸기는 replaceAll 하나로 본문과 셀을 같이 바꾼다.
import type { HwpDocument } from '@rhwp/core';
import { t } from './i18n';
import { recordEdit } from './undo';
import { onScaleChange } from './zoom';
import { nextPaint } from './progress';

// 엔진이 돌려주는 줄별 사각형(쪽 단위 좌표). getPageInfo의 width와 같은 축이다.
type Rect = { pageIndex: number; x: number; y: number; width: number; height: number };
type SearchHit = {
  sec: number;
  para: number;
  charOffset: number;
  length: number;
  cellContext?: { parentPara: number; ctrlIdx: number; cellIdx: number; cellPara: number };
};
type OtherHits = { page: number; rects: { x: number; y: number; w: number; h: number }[] }[];
type FindCtx = {
  getDoc: () => HwpDocument | null;
  getViews: () => { el: HTMLDivElement }[];
  getScale: () => number;
  getPagesEl: () => HTMLElement;
  toast: (msg: string) => void;
  // 바꾸기를 쓸 수 있는지(고치기 모드이고 HWP·HWPX인지). main.ts가 살아 있는 값으로 답한다.
  canReplace: () => boolean;
  // 바꾸기가 문서를 고친 뒤 호출한다. main.ts가 쪽을 다시 조판·그리고, 바뀜을 표시하고, 토스트를 띄운다.
  commitReplace: (count: number) => void;
  // 형식별 찾기(Office 등). 함수를 돌려주면 rhwp 대신 그것으로 찾는다. 사각형은 배율 1의 쪽 px
  // (rhwp와 같이 getScale을 곱해 놓는다).
  // PDF처럼 글자를 비동기로 읽는 형식은 Promise를 돌려준다(기다리는 동안 더 새 찾기가 맡겨지면 버린다).
  search?: () => ((q: string) => OtherHits | Promise<OtherHits>) | null;
  // 형식별 바꾸기(Office 고치기). 돌려주면 형식별 찾기의 히트를 이것으로 바꾼다. one은 히트 목록(첫 사각형)과
  // 지금 순번을 받아 그 결과 하나만, all은 모두 바꾸고 바꾼 개수를 돌려준다.
  replaceOther?: () => {
    one(hits: { page: number; rect: { x: number; y: number; w: number; h: number } }[], index: number, q: string, r: string): boolean;
    all(q: string, r: string): number;
  } | null;
  // 히트로 옮겨 가기 전에 그 쪽을 보이게 한다(XLSX의 다른 시트로 바꾸기, 가로 스크롤 맞추기).
  reveal?: (page: number, rect: { x: number; y: number; w: number; h: number }) => void;
};

const UP = '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 15l-6-6-6 6"/></svg>';
const DOWN = '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 9l6 6 6-6"/></svg>';
const CLOSE = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12"/><path d="M18 6L6 18"/></svg>';

export function setupFind(ctx: FindCtx) {
  const viewer = document.getElementById('viewer') as HTMLElement;
  const bar = document.createElement('div');
  bar.className = 'findbar';
  bar.setAttribute('role', 'search');
  bar.hidden = true;
  bar.innerHTML = `
    <div class="find-row">
      <button type="button" class="find-btn find-toggle" data-act="toggle" aria-label="${t("바꾸기 칸 펼치기")}"
        aria-expanded="false" aria-controls="find-replace-row" hidden>${DOWN}</button>
      <input class="find-input" type="text" placeholder="${t("찾을 글자")}" aria-label="${t("찾을 글자")}"
        autocomplete="off" autocapitalize="off" enterkeyhint="next" />
      <span class="find-count" aria-live="polite"></span>
      <button type="button" class="find-btn" data-act="prev" aria-label="${t("이전 결과")}">${UP}</button>
      <button type="button" class="find-btn" data-act="next" aria-label="${t("다음 결과")}">${DOWN}</button>
      <button type="button" class="find-btn" data-act="close" aria-label="${t("찾기 닫기")}">${CLOSE}</button>
    </div>
    <div class="find-row" id="find-replace-row" hidden>
      <input class="find-input" id="find-replace-input" type="text" placeholder="${t("바꿀 글자")}" aria-label="${t("바꿀 글자")}"
        autocomplete="off" autocapitalize="off" enterkeyhint="done" />
      <button type="button" class="find-replace-btn" data-act="replace-one" aria-label="${t("지금 결과 바꾸기")}">${t("바꾸기")}</button>
      <button type="button" class="find-replace-btn" data-act="replace-all" aria-label="${t("모두 바꾸기")}">${t("모두")}</button>
    </div>
    <div class="find-progress" aria-hidden="true"><span></span></div>`;
  viewer.appendChild(bar);

  const input = bar.querySelector<HTMLInputElement>('.find-input')!;
  const countEl = bar.querySelector<HTMLElement>('.find-count')!;
  const toggle = bar.querySelector<HTMLButtonElement>('.find-toggle')!;
  const repRow = bar.querySelector<HTMLElement>('#find-replace-row')!;
  const repInput = bar.querySelector<HTMLInputElement>('#find-replace-input')!;
  const repOneBtn = bar.querySelector<HTMLButtonElement>('[data-act="replace-one"]')!;
  const repAllBtn = bar.querySelector<HTMLButtonElement>('[data-act="replace-all"]')!;

  let hits: (SearchHit | null)[] = []; // 문서 순서의 히트 목록(형식별 찾기의 히트는 null)
  let rects: Rect[][] = []; // 히트별 줄 사각형(hits와 같은 길이)
  let nodes: HTMLDivElement[][] = []; // 히트별 하이라이트 요소(hits와 같은 길이)
  const nodeRect = new WeakMap<HTMLDivElement, Rect>(); // 하이라이트가 가리키는 쪽 좌표(확대 때 다시 놓는다)
  let current = -1; // 지금 보고 있는 히트(0부터)
  let lastQuery = ''; // 마지막으로 검색을 돌린 글자(Enter 판단에 쓴다)
  let debounce = 0;
  let refreshTimer = 0;
  let repOpen = false; // 바꾸기 칸을 펼쳤는지(고치기에서 찾기를 닫으면 다시 접는다)
  let busyToken = 0; // 가장 최근에 맡긴 오래 걸릴 수 있는 일(찾기·바꾸기)

  // 긴 문서의 첫 찾기(수 초)·모두 바꾸기와 다시 조판은 메인 스레드를 붙잡는다. 찾기 막대 아래에
  // 얇은 흐르는 막대(.find-progress)를 먼저 그려 둔 뒤 일을 한다. 막대는 CSS transform 애니메이션이라
  // 붙잡힌 동안에도 돌고, 0.3초 안에 끝나는 일에서는 나타나지 않는다(app.css "진행 표시").
  // 기다리는 사이에 더 새 일이 맡겨지면 이 일은 건너뛴다(새 일이 같은 일을 다시 한다).
  async function whileBusy(fn: () => void | Promise<void>) {
    const mine = ++busyToken;
    bar.classList.add('busy');
    await nextPaint();
    if (mine !== busyToken) return;
    try {
      await fn();
    } finally {
      if (mine === busyToken) bar.classList.remove('busy');
    }
  }
  const searchSoon = () => { clearTimeout(debounce); void whileBusy(() => runSearch()); };

  // 고치기 가능 여부와 히트 수가 바뀔 때 바꾸기 칸·단추 상태를 맞춘다.
  function syncReplace() {
    const ok = ctx.canReplace();
    toggle.hidden = !ok;
    toggle.setAttribute('aria-expanded', String(repOpen));
    const show = ok && repOpen && !bar.hidden;
    repRow.hidden = !show;
    bar.classList.toggle('has-replace', show);
    bar.classList.toggle('rep-open', show);
    document.body.classList.toggle('replace-open', show);
    repOneBtn.disabled = repAllBtn.disabled = !ok || !hits.length;
  }

  function clearHighlights() {
    for (const v of ctx.getViews()) v.el.querySelectorAll('.find-hit').forEach((n) => n.remove());
    nodes = [];
  }

  function markCurrent() {
    for (const group of nodes) for (const n of group) n.classList.remove('cur');
    if (current >= 0 && nodes[current]) for (const n of nodes[current]) n.classList.add('cur');
    updateCounter();
  }

  function updateCounter() {
    if (!hits.length) {
      countEl.textContent = input.value.trim() ? t("없음") : '';
      return;
    }
    countEl.textContent = `${current + 1}/${hits.length}`;
  }

  // 지금 히트가 쪽 세로 가운데에 오도록 쪽 컨테이너를 굴린다.
  function scrollToCurrent() {
    const rs = rects[current];
    const pagesEl = ctx.getPagesEl();
    if (rs?.length && ctx.reveal) {
      const r = rs[0];
      const rectScale = ctx.getScale();
      ctx.reveal(r.pageIndex, { x: r.x * rectScale, y: r.y * rectScale, w: r.width * rectScale, h: r.height * rectScale });
    }
    const pageEl = rs?.length ? ctx.getViews()[rs[0].pageIndex]?.el : undefined;
    if (!pageEl) return;
    const scale = ctx.getScale();
    const center = pageEl.offsetTop + (rs![0].y + rs![0].height / 2) * scale;
    // 확대해서 쪽이 화면보다 넓으면 가로로도 히트를 가운데에 둔다.
    const middle = pageEl.offsetLeft + (rs![0].x + rs![0].width / 2) * scale;
    pagesEl.scrollTo({ top: Math.max(0, center - pagesEl.clientHeight / 2), left: Math.max(0, middle - pagesEl.clientWidth / 2), behavior: 'smooth' });
  }

  // selectFirst가 거짓이면 첫 히트를 자동으로 고르지 않는다(바꾸기 직후 현재를 임의로 옮길 때).
  // 형식별 찾기가 동기면 기다림 없이 끝까지 돈다(바꾸기 뒤 advanceAfterReplace가 바로 hits를 읽는다).
  async function runSearch(selectFirst = true) {
    const mine = busyToken;
    clearTimeout(debounce);
    const doc = ctx.getDoc();
    const q = input.value;
    lastQuery = q;
    clearHighlights();
    hits = [];
    rects = [];
    current = -1;
    const other = q ? ctx.search?.() : null;
    if (other) {
      let res = other(q);
      if (res instanceof Promise) {
        try {
          res = await res;
        } catch {
          res = [];
        }
        if (mine !== busyToken || bar.hidden || input.value !== q) return; // 더 새 찾기·닫기가 있었다
      }
      for (const h of res) {
        if (!h.rects.length) continue;
        hits.push(null);
        rects.push(h.rects.map((r) => ({ pageIndex: h.page, x: r.x, y: r.y, width: r.w, height: r.h })));
      }
    } else if (doc && q) {
      let found: SearchHit[] = [];
      try {
        found = JSON.parse(doc.searchAllText(q, false, true)) as SearchHit[];
      } catch {
        found = [];
      }
      const scale = ctx.getScale();
      for (const h of Array.isArray(found) ? found : []) {
        let rs: Rect[] = [];
        try {
          // 셀 히트는 셀 선택 사각형으로, 본문 히트는 본문 선택 사각형으로 얻는다.
          rs = h.cellContext
            ? (JSON.parse(doc.getSelectionRectsInCell(h.sec, h.cellContext.parentPara, h.cellContext.ctrlIdx, h.cellContext.cellIdx, h.cellContext.cellPara, h.charOffset, h.cellContext.cellPara, h.charOffset + h.length)) as Rect[])
            : (JSON.parse(doc.getSelectionRects(h.sec, h.para, h.charOffset, h.para, h.charOffset + h.length)) as Rect[]);
        } catch {
          continue; // 중첩 표 등 좌표를 못 얻는 히트는 세지 않는다.
        }
        if (!Array.isArray(rs) || !rs.length) continue;
        hits.push(h);
        rects.push(rs);
      }
    }
    // 하이라이트를 쪽 위에 놓는다.
    const views = ctx.getViews();
    const scale = ctx.getScale();
    nodes = rects.map((rs, i) =>
      rs
        .map((r) => {
          const page = views[r.pageIndex];
          if (!page) return null;
          const d = document.createElement('div');
          d.className = 'find-hit';
          nodeRect.set(d, r);
          placeHit(d, r, scale);
          page.el.appendChild(d);
          return d;
        })
        .filter((d): d is HTMLDivElement => !!d),
    );
    if (selectFirst && hits.length) {
      current = 0;
      markCurrent();
      scrollToCurrent();
    } else {
      updateCounter();
    }
    syncReplace();
  }

  function placeHit(d: HTMLDivElement, r: Rect, scale: number) {
    d.style.left = `${r.x * scale}px`;
    d.style.top = `${r.y * scale}px`;
    d.style.width = `${r.width * scale}px`;
    d.style.height = `${r.height * scale}px`;
  }

  // 확대·축소·화면 돌림: 얹어 둔 하이라이트를 새 배율로 다시 놓는다(검색은 다시 하지 않는다).
  onScaleChange(() => {
    const scale = ctx.getScale();
    for (const group of nodes) for (const d of group) { const r = nodeRect.get(d); if (r) placeHit(d, r, scale); }
  });

  function move(step: number) {
    if (!hits.length) return;
    current = (current + step + hits.length) % hits.length;
    markCurrent();
    scrollToCurrent();
  }

  // ── 바꾸기 ────────────────────────────────────────────────
  // 히트 자리의 실제 글자를 다시 읽는다. 바꾸기는 위치로 문서를 고치므로,
  // 검색 뒤 문서가 바뀌어 히트가 밀렸다면 여기서 걸러 낸다.
  function hitTextAt(doc: HwpDocument, h: SearchHit): string | null {
    try {
      const t = h.cellContext
        ? doc.getTextInCell(h.sec, h.cellContext.parentPara, h.cellContext.ctrlIdx, h.cellContext.cellIdx, h.cellContext.cellPara, h.charOffset, h.length)
        : doc.getTextRange(h.sec, h.para, h.charOffset, h.length);
      return typeof t === 'string' ? t : null;
    } catch {
      return null;
    }
  }

  // 바꾼 히트는 목록에서 사라졌다. 검색을 다시 얹고 바뀌기 전과 같은 서열의
  // 히트를 현재로 삼아, 바꾸기 연타가 자연스럽게 다음 자리로 옮겨 가게 한다.
  function advanceAfterReplace(before: number) {
    void runSearch(false); // HWP·Office 찾기는 동기라 여기서 hits가 이미 채워져 있다
    current = hits.length ? Math.min(before, hits.length - 1) : -1;
    if (current >= 0) {
      markCurrent();
      scrollToCurrent();
    } else {
      updateCounter();
    }
  }

  function replaceCurrent() {
    const doc = ctx.getDoc();
    const q = input.value;
    const h = current >= 0 ? hits[current] : undefined;
    const other = h === null ? ctx.replaceOther?.() : null;
    if (other) {
      // 형식별(Office): 히트의 첫 사각형으로 자리를 찾아 그 결과 하나만 바꾼다.
      const list = rects.map((rs) => ({ page: rs[0].pageIndex, rect: { x: rs[0].x, y: rs[0].y, w: rs[0].width, h: rs[0].height } }));
      if (!q || !other.one(list, current, q, repInput.value)) { ctx.toast(t("지금 자리를 바꾸지 못했어요")); return; }
      const before = current;
      ctx.commitReplace(1);
      advanceAfterReplace(before);
      return;
    }
    if (!doc || !q || !h) return;
    const text = hitTextAt(doc, h);
    if (text === null || text.toLowerCase() !== q.toLowerCase()) {
      ctx.toast(t("문서가 바뀌었어요. 찾기를 다시 해요"));
      void runSearch();
      return;
    }
    recordEdit(doc); // 바꾸기 전 상태를 되돌리기 대열에 남긴다.
    try {
      // 셀 히트는 셀 전용 원자 치환, 본문 히트는 위치 치환으로 바꾼다.
      const res: { ok?: boolean } = h.cellContext
        ? JSON.parse(doc.replaceTextInCellDeferredPagination(h.sec, h.cellContext.parentPara, h.cellContext.ctrlIdx, h.cellContext.cellIdx, h.cellContext.cellPara, h.charOffset, h.length, repInput.value))
        : JSON.parse(doc.replaceText(h.sec, h.para, h.charOffset, h.length, repInput.value));
      if (res.ok === false) throw new Error('바꾸기 실패');
    } catch {
      ctx.toast(t("지금 자리를 바꾸지 못했어요"));
      return;
    }
    const before = current;
    ctx.commitReplace(1);
    advanceAfterReplace(before);
  }

  function replaceAllHits() {
    const doc = ctx.getDoc();
    const q = input.value;
    const other = hits[0] === null ? ctx.replaceOther?.() : null;
    if (other) {
      if (!q) return;
      ctx.commitReplace(other.all(q, repInput.value));
      void runSearch();
      return;
    }
    if (!doc || !q || !hits.length) return;
    recordEdit(doc); // 바꾸기 전 상태를 되돌리기 대열에 남긴다.
    // 찾기 막대의 검색(대소문자 무시)과 같게 case_sensitive=false로 바꾼다.
    let n = 0;
    try {
      const res = JSON.parse(doc.replaceAll(q, repInput.value, false)) as { ok?: boolean; count?: number };
      if (res.ok === false) throw new Error('모두 바꾸기 실패');
      n = typeof res.count === 'number' ? res.count : hits.length;
    } catch {
      ctx.toast(t("모두 바꾸지 못했어요"));
      return;
    }
    ctx.commitReplace(n);
    void runSearch(); // 남은 히트(보통 없음)를 다시 얹는다
  }

  /** 찾기 막대를 연다. q가 있으면 그 글자로 바로 찾는다(보내기 전 점검의 미리 보기). */
  function open(q?: string) {
    if (q !== undefined) input.value = q;
    bar.hidden = false;
    document.body.classList.add('find-open');
    syncReplace();
    input.focus();
    input.select();
    // 닫으며 지웠던 하이라이트를 같은 글자로 다시 찾아 보여 준다.
    if (input.value) searchSoon();
    else updateCounter();
  }

  function close() {
    bar.hidden = true;
    document.body.classList.remove('find-open');
    repOpen = false; // 다음에 열 때는 찾기 한 줄부터 본다.
    syncReplace();
    busyToken++; // 기다리던 찾기는 건너뛴다.
    bar.classList.remove('busy');
    clearHighlights(); // 닫으면 하이라이트를 모두 거둔다.
    hits = [];
    rects = [];
    current = -1;
    lastQuery = '';
    input.blur();
  }

  // 문서가 바뀌거나 쪽이 다시 나뉘었을 때 결과를 다시 얹는다(짧게 모아 한 번).
  function refresh() {
    if (bar.hidden || !input.value) return;
    clearTimeout(refreshTimer);
    refreshTimer = setTimeout(() => {
      if (!bar.hidden && input.value) searchSoon();
    }, 120);
  }

  let composing = false;
  input.addEventListener('input', () => {
    if (composing) return; // 조합 중에는 흔들리는 값으로 검색하지 않는다.
    clearTimeout(debounce);
    debounce = setTimeout(searchSoon, 250);
  });
  input.addEventListener('compositionstart', () => {
    composing = true;
  });
  // 한글 조합이 끝났을 때만 검색한다.
  input.addEventListener('compositionend', () => {
    composing = false;
    clearTimeout(debounce);
    debounce = setTimeout(searchSoon, 80);
  });
  input.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      if (input.value !== lastQuery) searchSoon(); // 새 글자면 첫 결과부터
      else move(e.shiftKey ? -1 : 1); // Enter는 다음, Shift+Enter는 이전
    } else if (e.key === 'Escape') {
      close();
    }
  });
  bar.querySelector('[data-act="prev"]')!.addEventListener('click', () => move(-1));
  bar.querySelector('[data-act="next"]')!.addEventListener('click', () => move(1));
  bar.querySelector('[data-act="close"]')!.addEventListener('click', close);
  toggle.addEventListener('click', () => {
    repOpen = !repOpen;
    syncReplace();
    if (repOpen) repInput.focus();
    else input.focus();
  });
  repOneBtn.addEventListener('click', () => void whileBusy(replaceCurrent));
  repAllBtn.addEventListener('click', () => void whileBusy(replaceAllHits));
  repInput.addEventListener('keydown', (e) => {
    if (e.isComposing) return; // 한글 조합 중 Enter는 무시한다.
    if (e.key === 'Enter') {
      e.preventDefault();
      void whileBusy(replaceCurrent);
    } else if (e.key === 'Escape') {
      close();
    }
  });

  // 쪽 목록이 갈아엎어지는 변화(문서 열기, 쪽수 변화)만 지켜본다.
  // 하이라이트는 .page 안에 놓이므로 이 감시가 스스로를 다시 부르지 않는다.
  new MutationObserver(refresh).observe(ctx.getPagesEl(), { childList: true });

  return { open, close, refresh, syncReplace };
}
