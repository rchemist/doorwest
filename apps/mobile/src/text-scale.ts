// 글자 크기(Q5 Larger Text): 기기의 동적 글자 설정을 읽어 앱 화면 배율 --fs에 반영한다.
// 앱 막대·시트·단추만 키우고, 문서 쪽과 읽기 모드 본문은 제각각 두는 크기를 그대로 쓴다.
// 근거: iOS는 WKWebView에서 숨은 견본에 -apple-system-body를 주어 계산 크기(기준 17px)를 읽고,
// Android는 웹뷰 기본 글자 배율(textZoom)을 100으로 고정해 화면이 이중으로 커지지 않게 막은 뒤
// 시스템 배수(fontScale)를 MainActivity.kt의 TextScaleBridge 다리로 받는다.
// 둘 다 없는 환경(바탕화면 브라우저·시험)은 1배로 둔다. 견본은 넉넉히 1~2배로 막춘다.
// 순수 계산(clampScale)은 fixtures/text-scale.test.mjs가 바로 시험한다.

/** 견본 계산 크기(px)와 네이티브 배수 중 있는 것을 1~2배로 막춰 준다. 둘 다 없으면 1배. */
export function clampScale(probePx?: number | null, nativeScale?: number | null): number {
  const raw = typeof nativeScale === 'number' && nativeScale > 0 ? nativeScale
    : typeof probePx === 'number' && probePx > 0 ? probePx / 17 : 1;
  return Math.min(2, Math.max(1, raw));
}

const PROBE_STYLE = 'position:absolute;top:0;visibility:hidden;white-space:nowrap;font:-apple-system-body;';
const RECHECK_MS = 250;

export function setupTextScale(): void {
  const root = document.documentElement;
  let timer = 0;

  // iOS 동적 글자: 잘못된 글꼴 줄임말은 그냥 버려지므로, 지원하지 않는 환경에서는
  // 견본이 물려받은 16px가 나와 1배로 떨어진다(시험·바탕화면에서도 화면이 안 흔들린다).
  const probePx = (): number | null => {
    try {
      const el = document.createElement('span');
      el.setAttribute('aria-hidden', 'true');
      el.style.cssText = PROBE_STYLE;
      root.appendChild(el);
      const px = parseFloat(getComputedStyle(el).fontSize);
      el.remove();
      return Number.isFinite(px) && px > 0 ? px : null;
    } catch {
      return null;
    }
  };

  // Android 다리(MainActivity.kt의 TextScaleBridge). 없는 환경에서는 조용히 건너뛴다.
  const nativeScale = (): number | null => {
    const w = window as unknown as { DoorWestTextScale?: { scale?: () => number } };
    try {
      const v = w.DoorWestTextScale?.scale?.();
      return typeof v === 'number' && v > 0 ? v : null;
    } catch {
      return null;
    }
  };

  const apply = () => {
    root.style.setProperty('--fs', String(clampScale(probePx(), nativeScale())));
  };
  // 설정을 다녀오거나 화면을 다시 그릴 때 다시 읽는다(기기 글자 크기는 앱 밖에서 바뀐다).
  const queue = () => {
    if (timer) clearTimeout(timer);
    timer = window.setTimeout(() => { timer = 0; apply(); }, RECHECK_MS);
  };
  apply();
  document.addEventListener('visibilitychange', queue);
  window.addEventListener('resize', queue);
}
