// 화면 키보드 높이를 CSS 변수 --kb로 알린다. 아래에 붙은 칩 띠·시트·알림이 키보드 위로 올라오게 한다.
// iOS WKWebView는 키보드가 떠도 레이아웃 화면은 그대로이고 visualViewport만 줄어든다.
// 안드로이드는 MainActivity가 키보드 높이만큼 웹 화면을 줄이므로 여기 값은 0이 되어 두 처리가 겹치지 않는다.

const INPUT = 'input, textarea, [contenteditable="true"]';

/** 키보드에 가린 높이(px). 키보드가 없으면 0.
 *  iOS는 innerHeight도 보이는 영역을 따라 줄어들므로, 고정 요소의 기준인 레이아웃 높이(clientHeight)와 비교한다. */
function keyboardHeight(): number {
  const vv = window.visualViewport;
  if (!vv) return 0;
  const layout = document.documentElement.clientHeight || window.innerHeight;
  return Math.max(0, Math.round(layout - vv.height - vv.offsetTop));
}

// 포커스된 입력 칸이 키보드(와 그 위 칩 띠)에 가리면 보이는 곳 가운데로 옮긴다.
function revealFocused() {
  const el = document.activeElement as HTMLElement | null;
  if (!el || !el.matches(INPUT)) return;
  const vv = window.visualViewport;
  const bottom = vv ? vv.offsetTop + vv.height : document.documentElement.clientHeight;
  const strip = document.querySelector('.mi-chips')?.getBoundingClientRect().height ?? 0;
  const r = el.getBoundingClientRect();
  if (r.bottom > bottom - strip || r.top < (vv?.offsetTop ?? 0)) el.scrollIntoView({ block: 'center', inline: 'nearest' });
}

export function trackKeyboard() {
  const root = document.documentElement;
  let last = -1;
  const update = () => {
    const kb = keyboardHeight();
    if (kb !== last) {
      const grew = kb > last;
      last = kb;
      root.style.setProperty('--kb', `${kb}px`);
      if (grew) requestAnimationFrame(revealFocused);
    }
  };
  window.visualViewport?.addEventListener('resize', update);
  window.visualViewport?.addEventListener('scroll', update);
  window.addEventListener('resize', () => { update(); requestAnimationFrame(revealFocused); }); // 안드로이드: 웹 화면 자체가 줄어든다
  // 키보드가 이미 떠 있는 채로 다른 칸을 누른 경우.
  document.addEventListener('focusin', (e) => {
    if ((e.target as HTMLElement).matches?.(INPUT)) setTimeout(revealFocused, 300);
  });
  update();
}
