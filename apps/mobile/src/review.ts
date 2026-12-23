// 앱 안 별점 요청. 일이 잘 끝난 뒤 조용한 순간에만 스토어 별점 창을 부탁한다.
// - 원래 형식 보내기(공유 시트까지 넘김) 3번째, 또는 고친 내용 저장 3번째 중 먼저 오는 때
// - 120일에 한 번, 모두 합쳐 3번까지. 처음 쓴 날로부터 하루 동안은 묻지 않는다.
// - 시트·대화 상자·키보드가 열려 있거나 앱이 가려져 있으면 미뤄 두었다가 조용해지면 묻는다.
// 별점 창은 OS가 그린다. Android는 MainActivity가 붙인 "DoorWestReview" 다리(ReviewBridge.kt,
// Play 인앱 리뷰), iOS는 Rust 명령 request_review(SKStoreReviewController)다.
// 창을 실제로 띄울지는 OS가 정한다(Play에서 받지 않은 앱·횟수 제한이면 조용히 아무것도 안 한다).
// 기록은 이 기기의 localStorage "dw.review.v1"에만 둔다. 서버로 나가는 길은 없다.

import { invoke } from '@tauri-apps/api/core';

type DoorWestReview = { request(): boolean };
type State = {
  firstSeen: number; // 처음 쓴 때(ms)
  send: number; // 마지막으로 물은 뒤 보낸 횟수
  save: number; // 마지막으로 물은 뒤 저장한 횟수
  asks: number; // 지금까지 물은 횟수
  lastAsk: number; // 마지막으로 물은 때(ms), 없으면 0
  pending: boolean; // 조건은 찼지만 조용한 순간을 기다리는 중
};

const KEY = 'dw.review.v1';
const DAY = 24 * 60 * 60 * 1000;
const NEED = 3;
const GAP = 120 * DAY;
const MAX_ASKS = 3;
const SETTLE_MS = 2500; // 토스트·시트 애니메이션이 가라앉을 때까지
const RETRY_MS = 4000;
const MAX_TRIES = 5;

function load(): State {
  let s: Partial<State> = {};
  try { s = JSON.parse(localStorage.getItem(KEY) ?? '{}') ?? {}; } catch { /* 깨졌으면 새로 */ }
  const num = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
  return {
    firstSeen: num(s.firstSeen) || Date.now(),
    send: num(s.send),
    save: num(s.save),
    asks: num(s.asks),
    lastAsk: num(s.lastAsk),
    pending: s.pending === true,
  };
}
function store(s: State) {
  try { localStorage.setItem(KEY, JSON.stringify(s)); } catch { /* 못 기억해도 앱은 산다 */ }
}

/** 지금 물어도 되는 시기인가(횟수·간격·설치 첫날). */
function allowedNow(s: State, now = Date.now()): boolean {
  if (s.asks >= MAX_ASKS) return false;
  if (now - s.firstSeen < DAY) return false;
  if (s.lastAsk && now - s.lastAsk < GAP) return false;
  return true;
}

/** 화면이 조용한가: 앱이 보이고, 시트·대화 상자·처음 안내가 닫혀 있고, 입력 중(키보드)이 아니다. */
function calm(): boolean {
  if (document.visibilityState !== 'visible') return false;
  for (const el of document.querySelectorAll<HTMLElement>('[role="dialog"], #scrim, #onboarding')) {
    if (!el.hidden && el.getClientRects().length > 0) return false; // offsetParent는 fixed 시트에서 늘 null이라 못 쓴다
  }
  const a = document.activeElement as HTMLElement | null;
  if (a && (a.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(a.tagName))) return false;
  // 키보드가 올라오면 보이는 높이가 크게 줄어든다.
  const vv = window.visualViewport;
  if (vv && vv.height < window.innerHeight * 0.8) return false;
  return true;
}

async function requestStoreReview(): Promise<boolean> {
  const bridge = (window as unknown as { DoorWestReview?: DoorWestReview }).DoorWestReview;
  if (bridge?.request) {
    try { return bridge.request() === true; } catch { return false; }
  }
  try { return (await invoke<boolean>('request_review')) === true; } catch { return false; }
}

let timer = 0;
let tries = 0;
let sendAt = 0; // 보내기로 조건이 찬 때. 앱으로 돌아오면 묻는다.

/** 미뤄 둔 요청이 있으면 delay 뒤 조용한지 보고 묻는다. 조용하지 않으면 몇 번 더 기다린다. */
function schedule(delay: number) {
  clearTimeout(timer);
  timer = window.setTimeout(async () => {
    const s = load();
    if (!s.pending) return;
    if (!allowedNow(s)) return; // 시기가 오면 다음 성공·다음 실행 때 다시 본다.
    if (!calm()) {
      if (++tries < MAX_TRIES) schedule(RETRY_MS);
      return;
    }
    tries = 0;
    const ok = await requestStoreReview();
    console.log(`S0 review request ok=${ok}`);
    // 다리가 없는 곳(데스크톱·개발 브라우저)에서는 물은 것으로 치지 않는다.
    if (!ok) return;
    const now = Date.now();
    store({ ...s, send: 0, save: 0, asks: s.asks + 1, lastAsk: now, pending: false });
  }, delay);
}

/**
 * 보내기(send)·저장(save)이 잘 끝났을 때 한 번 부른다.
 * 보내기는 OS 공유 시트가 떠 있는 동안이므로 바로 묻지 않고, 앱으로 돌아오거나
 * 다음 실행 때처럼 화면이 조용해진 뒤에 묻는다.
 */
export function noteSuccess(kind: 'send' | 'save'): void {
  const s = load();
  s[kind] += 1;
  if (s.send >= NEED || s.save >= NEED) s.pending = true;
  store(s);
  if (!s.pending) return;
  tries = 0;
  if (kind === 'save') schedule(SETTLE_MS);
  else sendAt = Date.now();
}

// 보내기 직후: 공유 시트가 내려가 앱으로 돌아왔을 때(가려졌다 다시 보일 때) 묻는다.
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState !== 'visible') return;
  if (!sendAt) return;
  sendAt = 0;
  tries = 0;
  schedule(SETTLE_MS);
});

// 처음 쓴 때를 기록하고, 지난번에 미뤄 둔 요청이 있으면 앱을 연 뒤 조용할 때 묻는다.
{
  const s = load();
  store(s);
  if (s.pending) schedule(SETTLE_MS * 2);
}
