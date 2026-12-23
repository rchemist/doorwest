// 제출 기한 띠: 문서가 열리고 첫 쪽을 그린 뒤 한가할 때 문서 글자에서 기한을 찾아 띠로 알린다.
//   ⏰ 12월 5일(금)까지 · D-3   [+] [×]
// 띠를 누르면 찾은 기한 목록 시트, [+]는 가장 가까운 기한을 캘린더 새 일정 화면으로 넘긴다(calendar.ts), [×]는 이 문서의 띠를 숨긴다.
// 가장 가까운 미래 기한은 홈 목록의 D-n에도 쓰도록 기기에 기억한다(deadline-store.ts). 찾는 일은 조용히 한다: 글자를 못 얻는
// 형식·못 찾은 문서는 아무것도 보이지 않고, 오류도 띄우지 않는다.
import { addDeadlineToCalendar } from './calendar.ts';
import { dateLabel, daysLeft, dLabel, findDeadlines, todayYmd, type Deadline } from './deadline-find.ts';
import { t } from './i18n.ts';
import { bandHidden, hideBand, rememberDeadline } from './deadline-store.ts';

export type DeadlineCtx = {
  id: string;
  name: string;
  /** 문서 전체 글자. 못 얻는 형식이면 null. 쓰는 동안 문서가 바뀌면(isCurrent가 false) 중단한다. */
  getText: (yieldNow: () => Promise<void>) => Promise<string | null>;
  isCurrent: () => boolean;
  toast: (msg: string) => void;
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
};

type Found = Deadline & { snippet: string };

// 기호 글자 대신 인라인 SVG 아이콘(2026-11-26 규칙): currentColor로 주위 글자색을 따르고 크기는 app.css에서 글자 크기를 따른다.
const CLOCK = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="13" r="8"/><path d="M12 9v4l2 2"/><path d="M5 3 2 6"/><path d="m22 6-3-3"/></svg>';
const PLUS = '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14"/><path d="M5 12h14"/></svg>';
const CLOSE = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12"/><path d="M18 6L6 18"/></svg>';

const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

let band: HTMLElement | null = null;
let seq = 0;

/** 화면이 한가할 때까지 기다린다(requestIdleCallback이 없는 웹뷰는 짧은 타임아웃). */
const idle = (): Promise<void> => new Promise((resolve) => {
  const ric = (window as unknown as { requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => void }).requestIdleCallback;
  if (ric) ric(() => resolve(), { timeout: 1500 });
  else setTimeout(resolve, 150);
});

/** 열려 있던 띠를 치운다(다른 문서를 열 때). 찾는 중이던 일도 버린다. */
export function clearDeadlineBand() {
  seq++;
  band?.remove();
  band = null;
  document.body.classList.remove('deadline-on');
}

/** 이 문서의 기한을 찾아 띠를 띄우고 홈 D-n을 갱신한다. 열 때마다 새로 계산한다. */
export async function startDeadlineScan(ctx: DeadlineCtx): Promise<void> {
  clearDeadlineBand();
  const my = seq;
  try {
    await idle();
    if (my !== seq || !ctx.isCurrent()) return;
    const text = await ctx.getText(idle);
    if (text === null || my !== seq || !ctx.isCurrent()) return;
    const today = todayYmd();
    const all: Found[] = findDeadlines(text, today).map((f) => ({ ...f, snippet: snippetOf(text, f) }));
    const future = all.filter((f) => daysLeft(f.date, today) >= 0);
    rememberDeadline(ctx.id, future[0]?.iso ?? null); // 가장 가까운 미래 기한(찾은 것은 날짜 순)
    if (!future.length || bandHidden(ctx.id)) return;
    showBand(ctx, all, future[0]);
  } catch (e) {
    console.error('S0 deadline scan failed', e); // 조용히: 화면에는 아무것도 띄우지 않는다
  }
}

/** 날짜 앞뒤 글을 한 줄로 줄인 것("…참가 신청서는 12월 5일(금)까지 제출해…"). */
function snippetOf(text: string, f: Deadline): string {
  const a = Math.max(0, f.start - 14), b = Math.min(text.length, f.end + 14);
  const s = text.slice(a, b).replace(/\s+/g, ' ').trim();
  return `${a > 0 ? '…' : ''}${s}${b < text.length ? '…' : ''}`;
}

function showBand(ctx: DeadlineCtx, all: Found[], next: Found) {
  const viewer = document.getElementById('viewer');
  if (!viewer) return;
  const today = todayYmd();
  const el = document.createElement('div');
  el.className = 'deadline-band';
  el.setAttribute('role', 'region');
  el.setAttribute('aria-label', t("제출 기한"));
  const n = daysLeft(next.date, today);
  const label = t("{date}까지 · {d}", { date: dateLabel(next.date, today), d: dLabel(n) });
  const listAria = t("제출 기한 {label}, 목록 보기", { label });
  el.innerHTML = `
    <button type="button" class="dl-main" data-act="list" aria-label="${esc(listAria)}"><span aria-hidden="true">${CLOCK}</span><span class="dl-text">${esc(label)}</span></button>
    <button type="button" class="dl-btn" data-act="add" aria-label="${esc(t("캘린더에 넣기"))}">${PLUS}</button>
    <button type="button" class="dl-btn" data-act="hide" aria-label="${esc(t("기한 띠 닫기"))}">${CLOSE}</button>`;
  el.querySelector('[data-act="list"]')!.addEventListener('click', () => openList(ctx, all));
  el.querySelector('[data-act="add"]')!.addEventListener('click', () => void addDeadlineToCalendar(ctx.name, next.iso, ctx.toast));
  el.querySelector('[data-act="hide"]')!.addEventListener('click', () => {
    hideBand(ctx.id);
    clearDeadlineBand();
  });
  viewer.appendChild(el);
  band = el;
  document.body.classList.add('deadline-on');
}

function openList(ctx: DeadlineCtx, all: Found[]) {
  const today = todayYmd();
  const rows = all.map((f, i) => {
    const n = daysLeft(f.date, today);
    const past = n < 0;
    return `<li class="dl-row${past ? ' past' : ''}">
      <div class="dl-info"><b>${esc(dateLabel(f.date, today))} · ${dLabel(n)}</b>${past ? `<i class="dl-overdue">${t("지남")}</i>` : ''}<span>${esc(f.snippet)}</span></div>
      ${past ? '' : `<button type="button" class="dl-btn dl-add" data-i="${i}" aria-label="${esc(t("{date} 캘린더에 넣기", { date: dateLabel(f.date, today) }))}">${PLUS}</button>`}
    </li>`;
  }).join('');
  ctx.openSheet(
    `<h2>${t("제출 기한")}</h2>
     <p class="foot" style="margin-top:0">${t("문서에서 찾은 날짜예요. +를 누르면 캘린더의 새 일정 화면이 열려요. 일정은 직접 저장해야 들어가요.")}</p>
     <ul class="dl-list">${rows}</ul>
     <button type="button" class="mi-clear" data-act="close">${t("닫기")}</button>`,
    (root) => {
      root.querySelectorAll<HTMLButtonElement>('.dl-add').forEach((b) => b.addEventListener('click', () => {
        const f = all[Number(b.dataset.i)];
        ctx.closeSheet();
        if (f) void addDeadlineToCalendar(ctx.name, f.iso, ctx.toast);
      }));
      root.querySelector('[data-act="close"]')!.addEventListener('click', ctx.closeSheet);
    },
  );
}
