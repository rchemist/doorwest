// 자동 촬영 상태 기계: 프레임(윤곽·움직임·선명도)과 시각만 보고 지금 찍을지를 정한다.
// 화면·네이티브·시계를 모르는 순수 함수라 node 단위 시험(fixtures/capture-auto.test.mjs)이 그대로 부른다.
// 시각은 부른 쪽(촬영 화면)이 performance.now()로 넘긴다.

/** 윤곽 네 꼭짓점: [x0,y0, x1,y1, x2,y2, x3,y3](왼위→오위→오아→왼아), 미리보기 기준 0~1. */
export type CamQuad = readonly [
  number, number, number, number, number, number, number, number,
];

/** 분석한 프레임 하나. quad는 찾은 종이 윤곽(없으면 null), motion은 자이로 크기(rad/s), sharp는 0~1. */
export type CamFrame = { quad: CamQuad | null; motion: number; sharp: number };

/** 안내 한 줄의 뜻: none=조용(윤곽 없음·이미 찍은 쪽), hold=그대로 멈춰 달라(불안정·세는 중), shot=찍은 직후. */
export type CaptureHint = 'none' | 'hold' | 'shot';

/** 안정 판정 창(최근 0.8초). */
const STABLE_MS = 800;
/** 창 가장자리 여유. 프레임 간격이 0.8초를 딱 나누지 않아도(실제는 10/s 안팎) 가장 오래된 표본이
 * 0.8초를 넘겨 남아 있어야 창이 차는 것과 같으므로, 필터엔 여유를 두고 판정은 0.8초 그대로 본다. */
const WIN_SLACK = 200;
/** 꼭짓점 흔들림 한도: 화면 대각선(미리보기 단위 0~1이므로 √2)의 1.5%. */
const MOVE_TOL = 0.015 * Math.SQRT2;
/** 손 떨림 한도(rad/s). */
const MOTION_MAX = 0.15;
/** 조건이 채워진 뒤 찌르기 전까지 세는 시간(둥근 진행 표시). */
const COUNTDOWN_MS = 500;
/** 같은 쪽 두 번 찍지 않기: 꼭짓점이 대각선의 15%를 넘게 움직이면 다른 쪽으로 본다. */
const RE_TRIGGER_MOVE = 0.15 * Math.SQRT2;
/** "찍었어요" 안내를 보이는 시간. */
const SHOT_HINT_MS = 1500;

type Sample = { t: number; q: CamQuad; motion: number; sharp: number };

/** 상태 기계의 한 지점. 화면은 이 값을 그대로 갖고 있다가 다음 프레임에 되돌려 준다. */
export type CaptureAutoState = {
  /** 최근 0.8초의 프레임 표본. */
  win: Sample[];
  /** 안정 조건이 채워지기 시작한 시각(0.5초 세기의 원점). 조건이 깨지면 null. */
  countdownFrom: number | null;
  /** 같은 쪽 두 번 찍지 않기: 마지막 자동 촬영 때의 윤곽. null이면 막고 있지 않다. */
  shotQuad: CamQuad | null;
  /** 막고 있는 동안 윤곽이 사라진 적이 있는지(사라졌다 나타나면 다음 촬영을 연다). */
  lostWhileShot: boolean;
  /** 마지막 촬영 시각("찍었어요" 안내용). */
  lastShotAt: number | null;
};

/** 처음 상태: 아직 본 프레임이 없고, 바로 찍을 수 있다. */
export function initialState(): CaptureAutoState {
  return { win: [], countdownFrom: null, shotQuad: null, lostWhileShot: false, lastShotAt: null };
}

/**
 * 찍은 뒤 상태 정리(순수): 창·세기를 비우고 "찍었어요" 시각을 적는다.
 * 막는 윤곽(shotQuad)은 셔터가 열린 순간의 것(anchor)을 쓴다 — 셔터 대기
 * (~1초) 중에 화면이 바뀌었어도(다음 쪽이 보여도) 막는 쪽이 바뀌지 않게 한다.
 * 화면이 바뀌었으면(지금 보이는 쪽이 막은 쪽과 멀거나 윤곽이 없으면) "사라짐"
 * 기억을 살려 다음 안정된 쪽이 바로 다시 찍힐 수 있게 한다. anchor가
 * undefined면(사진 가져오기) 막음은 그대로 두고 시각만 갱신한다.
 */
export function applyShot(
  state: CaptureAutoState,
  anchor: CamQuad | null | undefined,
  lastQuad: CamQuad | null,
  nowMs: number,
): CaptureAutoState {
  if (anchor === undefined) {
    return { win: [], countdownFrom: null, shotQuad: state.shotQuad, lostWhileShot: state.lostWhileShot, lastShotAt: nowMs };
  }
  const shotQuad = anchor ?? lastQuad ?? state.shotQuad;
  // 셔터 대기 중 한두 장의 깜빡임(탐지기 공백)은 페이지 교체가 아니다 — 지금
  // 보이는 쪽이 막은 쪽과 같으면 지운다. 바뀌었거나 없으면 살린다.
  const changed = !lastQuad || !shotQuad || cornerMove(lastQuad, shotQuad) > RE_TRIGGER_MOVE;
  return { win: [], countdownFrom: null, shotQuad, lostWhileShot: changed, lastShotAt: nowMs };
}

/** quad 값이 계약대로(0~1 유한수 여덟)인지. 어긋난 프레임은 윤곽 없는 것과 같게 본다. */
function isQuad(q: CamQuad): boolean {
  return q.length === 8 && q.every((n) => typeof n === 'number' && Number.isFinite(n) && n >= 0 && n <= 1);
}

/** 네 꼭짓점 중 가장 많이 벌어진 이동(미리보기 단위). */
function cornerMove(a: CamQuad, b: CamQuad): number {
  let m = 0;
  for (let i = 0; i < 8; i += 2) m = Math.max(m, Math.hypot(a[i] - b[i], a[i + 1] - b[i + 1]));
  return m;
}

/** 중앙값(짝수 개는 가운데 둘의 평균). */
function median(xs: number[]): number {
  const s = [...xs].sort((a, b) => a - b);
  const mid = s.length >> 1;
  return s.length % 2 === 1 ? s[mid] : (s[mid - 1] + s[mid]) / 2;
}

/**
 * 프레임 하나를 받아 상태를 한 칸 옮긴다. 상태를 바꾸지 않고 새 상태를 돌려준다.
 * - 찍는 조건: 윤곽이 있고, 최근 0.8초 내내 꼭짓점 이동 ≤ 대각선의 1.5%·motion < 0.15·sharp가 그 기간 중앙값 이상.
 *   조건이 0.5초 이어지면 shoot=true를 한 번 돌려준다(0.5초는 둥근 진행 표시로 보인다).
 * - 같은 쪽 두 번 찍지 않기: 찍은 뒤에는 윤곽이 사라졌다 다시 나타나거나 꼭짓점이 대각선의 15% 넘게 움직여야 다시 찍는다.
 * - hint: shot(찍은 직후 1.5초) > hold(윤곽이 있지만 불안정, 또는 세는 중) > none.
 */
export function step(
  state: CaptureAutoState,
  frame: CamFrame,
  nowMs: number,
): { state: CaptureAutoState; shoot: boolean; hint: CaptureHint } {
  let s = state;

  // 윤곽이 없거나 어긋난 프레임: 안정 창을 비우고, 찍었던 쪽이면 "사라짐"을 적어 둔다.
  if (frame.quad === null || !isQuad(frame.quad)) {
    if (s.shotQuad !== null) s = { ...s, lostWhileShot: true };
    s = { ...s, win: [], countdownFrom: null };
    return { state: s, shoot: false, hint: shotHint(s, nowMs) ? 'shot' : 'none' };
  }
  const q = frame.quad;

  // 같은 쪽 두 번 찍지 않기: 크게 움직였거나(>15%) 사라졌다 다시 나타났으면 막음을 푼다.
  if (s.shotQuad !== null && (cornerMove(q, s.shotQuad) > RE_TRIGGER_MOVE || s.lostWhileShot)) {
    s = { ...s, shotQuad: null, lostWhileShot: false };
  }

  // 최근 0.8초(여유 포함) 창을 쌓는다(훨씬 지난 표본은 버린다).
  const win: Sample[] = [...s.win, { t: nowMs, q, motion: frame.motion, sharp: frame.sharp }]
    .filter((x) => nowMs - x.t <= STABLE_MS + WIN_SLACK);
  s = { ...s, win };

  // 안정 조건: 창이 0.8초 이어졌고, 그 동안 꼭짓점·손 떨림이 한도 안이고, 이번 프레임이 창의 중앙값만큼 선명하다.
  const filled = win.length >= 2 && nowMs - win[0].t >= STABLE_MS;
  let maxMove = 0;
  for (let i = 0; i < win.length && maxMove <= MOVE_TOL; i++) {
    for (let j = i + 1; j < win.length; j++) maxMove = Math.max(maxMove, cornerMove(win[i].q, win[j].q));
  }
  const steady = filled
    && maxMove <= MOVE_TOL
    && win.every((x) => x.motion < MOTION_MAX)
    && frame.sharp >= median(win.map((x) => x.sharp));

  let shoot = false;
  // 세기는 다음 촬영을 열 수 있을 때(막고 있지 않을 때)만 한다. 막힌 쪽에서 조건이 유지돼도
  // 다시 찍는 것이 아니므로 세지 않고, 안내도 조용히 둔다(hint none).
  if (steady && s.shotQuad === null) {
    const from = s.countdownFrom ?? nowMs;
    if (s.countdownFrom === null) s = { ...s, countdownFrom: nowMs };
    if (nowMs - from >= COUNTDOWN_MS) {
      // 찍는다: 막음을 걸고, 창·세기를 비워 다음 촬영은 처음부터 다시 모으게 한다.
      shoot = true;
      s = { win: [], countdownFrom: null, shotQuad: q, lostWhileShot: false, lastShotAt: nowMs };
    }
  } else {
    s = { ...s, countdownFrom: null };
  }

  const hint: CaptureHint = shoot || shotHint(s, nowMs)
    ? 'shot'
    : !steady || s.countdownFrom !== null ? 'hold' : 'none';
  return { state: s, shoot, hint };
}

/** 마지막 촬영 뒤 1.5초 안인지. */
function shotHint(s: CaptureAutoState, nowMs: number): boolean {
  return s.lastShotAt !== null && nowMs - s.lastShotAt < SHOT_HINT_MS;
}
