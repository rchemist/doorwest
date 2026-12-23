// 집중 보기: 문서를 보는 동안(고치기 아닐 때) 아래로 넘기면 머리줄·기한 띠·아래 단추·읽기 도구 줄이
// 화면 밖으로 비켜나 문서만 남는다. 위로 조금 올리거나, 맨 위로 가거나, 문서를 한 번 누르면 돌아온다.
// 웹툰·전자책 앱과 같은 길이라 단추나 설정을 늘리지 않는다(판단 기준 6). 숨기는 것은 body.calm 한 가지이고
// 고치기·찾기 중에는 CSS가 무시한다.

const HIDE_AFTER = 6; // 아래로 이만큼(px) 넘기면 비켜난다
const SHOW_AFTER = 12; // 위로 이만큼 올리면 돌아온다
const TOP_ZONE = 24; // 맨 위 근처에서는 언제나 보인다
const DOUBLE_TAP_MS = 300; // 두 번 누르기(확대)와 겹치지 않게 한 번 누르기를 이만큼 기다린다
const FLING_MS = 1500; // 손을 뗀 뒤에도 관성으로 넘어가는 동안은 손가락 스크롤로 본다

export function setupCalmView() {
  const viewer = document.getElementById('viewer');
  if (!viewer) return;
  const last = new WeakMap<Element, number>();
  const skip = new WeakSet<Element>(); // 우리가 고친 스크롤이 부른 scroll 이벤트는 손가락 움직임이 아니다

  // 읽기 화면은 도구 줄이 접히고 펴질 때 글 칸의 위 끝이 움직인다. 그만큼 스크롤을 보정해 읽던 글이 제자리에 있게 한다.
  const set = (on: boolean) => {
    if (document.body.classList.contains('calm') === on) return;
    const rs = document.querySelector<HTMLElement>('#reader:not([hidden]) .rd-scroll');
    const before = rs?.getBoundingClientRect().top;
    document.body.classList.toggle('calm', on);
    if (!rs || before === undefined) return;
    const d = rs.getBoundingClientRect().top - before;
    if (!d) return;
    const y = rs.scrollTop;
    rs.scrollTop = y + d;
    if (rs.scrollTop !== y) skip.add(rs);
    last.set(rs, rs.scrollTop);
  };
  const scrollers = (el: Element) => el.id === 'pages' || el.classList.contains('rd-scroll');

  // 손가락·휠·키로 넘긴 스크롤에만 반응한다. 읽기 화면이 앞 글을 채우며 스스로 고치는 스크롤 같은 것은 무시한다.
  // 단추를 누른 것(끌지 않은 닿음)은 스크롤이 아니다. 그 뒤 앱이 고치는 스크롤(글자 크기 등)에 막대가 숨지 않게 한다.
  let dragging = false;
  let activeUntil = 0;
  const poke = () => { activeUntil = performance.now() + FLING_MS; };
  viewer.addEventListener('touchstart', () => { dragging = false; activeUntil = 0; }, { capture: true, passive: true });
  viewer.addEventListener('touchmove', () => { dragging = true; }, { capture: true, passive: true });
  const release = () => { if (dragging) poke(); dragging = false; };
  viewer.addEventListener('touchend', release, { capture: true, passive: true });
  viewer.addEventListener('touchcancel', release, { capture: true, passive: true });
  viewer.addEventListener('wheel', poke, { capture: true, passive: true });
  viewer.addEventListener('keydown', (e) => { if (/^(Arrow|Page|Home|End| )/.test(e.key)) poke(); }, { capture: true });
  viewer.addEventListener('click', () => { activeUntil = 0; }, { capture: true });
  const byUser = () => dragging || performance.now() < activeUntil;

  viewer.addEventListener('scroll', (e) => {
    const el = e.target as HTMLElement;
    if (!scrollers(el) || document.body.classList.contains('editing')) return;
    if (skip.delete(el)) return;
    const y = el.scrollTop;
    const prev = last.get(el) ?? y;
    last.set(el, y);
    if (!byUser()) return;
    if (y - prev > HIDE_AFTER && y >= TOP_ZONE) set(true);
    else if (prev - y > SHOW_AFTER || (y < TOP_ZONE && y < prev)) set(false);
  }, { capture: true, passive: true });

  // 문서를 한 번 누르면 숨김·보임을 바꾼다. 단추·입력·띠를 누른 것은 그 자체의 일이라 건드리지 않는다.
  let timer = 0;
  viewer.addEventListener('click', (e) => {
    if (document.body.classList.contains('editing')) return;
    const target = e.target as HTMLElement;
    if (!target.closest('#pages, .rd-scroll')) return;
    if (target.closest('button, a, input, textarea, select, [role="button"], .deadline-band')) return;
    if (timer) { clearTimeout(timer); timer = 0; return; } // 두 번 누르기: 확대에 맡긴다
    timer = window.setTimeout(() => {
      timer = 0;
      set(!document.body.classList.contains('calm'));
    }, DOUBLE_TAP_MS);
  });

  // 키보드·스크린 리더로 숨은 막대에 들어가면 다시 보여 준다.
  viewer.addEventListener('focusin', (e) => {
    if ((e.target as HTMLElement).closest('.topbar, .capsule, .deadline-band, .rd-bar, .rd-voice')) set(false);
  });

  // 문서를 닫거나 새로 열면 막대가 보이는 상태로 시작한다.
  new MutationObserver(() => { if (viewer.hidden) set(false); }).observe(viewer, { attributes: true, attributeFilter: ['hidden'] });
}
