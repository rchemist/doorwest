// 자체 촬영 다리: 웹 쪽 한 모듈이 두 플랫폼을 감싼다.
// iOS는 Rust 명령(camera_open·camera_shoot·camera_torch·camera_close)+camera-frame 이벤트,
// Android는 window.DoorWestCamera 다리 + window.__dwCam* 되부름(기존 ScanBridge·__dwScanDone 관례와 같다).
// e2e 시험은 window.__dwCameraFake를 꽂는다(모양은 CamSession과 같다). 두 쪽 다 없으면 open()이 'unavailable'로 끝난다.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { CamQuad } from './capture-auto.ts';

/** 미리보기가 분석한 프레임 하나(목표 10/s). quad는 미리보기 기준 0~1, motion은 자이로 크기(rad/s), sharp는 0~1. */
export type CamFrame = { quad: CamQuad | null; motion: number; sharp: number };

/** 찍은 사진 한 장: 센서 해상도로 scan-tmp/cap/에 쓴 JPEG 경로와, 그 사진 기준으로 다시 찾은 윤곽. */
export type CamShot = { path: string; w: number; h: number; quad: CamQuad | null };

/** 카메를 열은 결과. denied는 권한 거절(설정 화면으로), unavailable은 카메라가 없거나 시작 실패(OS 스캐너 대체). */
export type CamOpen = { ok: true } | { ok: false; reason: 'denied' | 'unavailable' };

/** 카메라 한 세션. 화면이 어떻게 끝나도(완료·닫기·예외·앱 뒤로) close()를 반드시 부른다. */
export type CamSession = {
  /** 권한을 묻고(처음만) 뒤 카메라를 켠다. book은 책 두 쪽 모드 표식(R15.3에서 쓴다). */
  open(opts: { book: boolean }): Promise<CamOpen>;
  /** 분석한 프레임마다 cb를 부른다. 프레임을 그만 받으려면 돌려준 함수를 부른다. */
  frames(cb: (f: CamFrame) => void): Promise<() => void>;
  /** 센서 해상도 사진을 찍어 scan-tmp에 쓰고 그 경로·윤곽을 돌려준다. */
  shoot(): Promise<CamShot>;
  /** 손전등. 실패해도 촬영은 계속한다. */
  torch(on: boolean): void;
  /** 미리보기를 떼고 WebView를 불투명으로 되돌린다. 여러 번 불러도 안전해야 한다. */
  close(): void;
};

/** iOS 기기인지. scan.ts와 같은 규칙(iPadOS가 데스크톱 사이트로 보일 때는 Macintosh + 터치). */
const isIos = (): boolean =>
  /iPhone|iPad|iPod/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

/** Android 다리(CameraBridge.kt 예정). open·shoot은 true를 돌려주면 답이 __dwCam* 되부름으로 온다. */
type AndroidCam = {
  open(json: string): boolean;
  shoot(): boolean;
  torch(on: boolean): void;
  close(): void;
  openSettings?(): void;
};
const androidCam = (): AndroidCam | undefined => {
  const b = (window as unknown as { DoorWestCamera?: Partial<AndroidCam> }).DoorWestCamera;
  return typeof b?.open === 'function' && typeof b?.shoot === 'function' ? (b as AndroidCam) : undefined;
};

/** 되부름 답을 기다리는 시간(ms). 지나면 unavailable·실패로 끝낸다(화면이 멈춰 서지 않게). */
const ANSWER_TIMEOUT_MS = 10_000;

// ── 네이티브가 준 값을 계약대로 다듬는다(json 문자열도 받는다). 어긋난 값은 없는 것·0으로 본다. ──
function tidyQuad(v: unknown): CamQuad | null {
  let q: unknown = v;
  if (typeof q === 'string') {
    try { q = JSON.parse(q); } catch { return null; }
  }
  if (!Array.isArray(q) || q.length !== 8 || !q.every((n) => typeof n === 'number' && Number.isFinite(n))) return null;
  return q.map((n) => Math.min(Math.max(n, 0), 1)) as unknown as CamQuad;
}
function tidyFrame(v: unknown): CamFrame {
  const o = (typeof v === 'object' && v !== null ? v : {}) as Record<string, unknown>;
  const num = (x: unknown) => (typeof x === 'number' && Number.isFinite(x) ? x : 0);
  return { quad: tidyQuad(o.quad), motion: Math.abs(num(o.motion)), sharp: Math.min(Math.max(num(o.sharp), 0), 1) };
}
function tidyOpen(v: unknown): CamOpen {
  const o = (typeof v === 'object' && v !== null ? v : {}) as Record<string, unknown>;
  if (o.ok === true) return { ok: true };
  return { ok: false, reason: o.reason === 'denied' ? 'denied' : 'unavailable' };
}
function tidyShot(v: unknown): CamShot | null {
  const o = (typeof v === 'object' && v !== null ? v : {}) as Record<string, unknown>;
  if (typeof o.path !== 'string' || o.path === '') return null;
  const num = (x: unknown) => (typeof x === 'number' && Number.isFinite(x) && x > 0 ? x : 0);
  return { path: o.path, w: num(o.w), h: num(o.h), quad: tidyQuad(o.quad) };
}

// ── iOS: Rust 명령 + camera-frame 이벤트 ──
function iosSession(): CamSession {
  return {
    async open({ book }) {
      try {
        return tidyOpen(await invoke<unknown>('camera_open', { book }));
      } catch {
        return { ok: false, reason: 'unavailable' }; // 명령이 아직 없거나 초기화 실패
      }
    },
    async frames(cb) {
      try {
        const un = await listen<unknown>('camera-frame', (ev) => cb(tidyFrame(ev.payload)));
        return () => un();
      } catch {
        return () => {}; // Tauri 밖: 프레임이 오지 않는다(수동 촬영은 가능)
      }
    },
    async shoot() {
      const s = tidyShot(await invoke<unknown>('camera_shoot'));
      if (!s) throw new Error('camera shot payload');
      return s;
    },
    torch(on) { void invoke('camera_torch', { on }).catch(() => {}); },
    close() { void invoke('camera_close').catch(() => {}); },
  };
}

// ── Android: 다리 + __dwCamOpen·__dwCamFrame·__dwCamShot 되부름 ──
function androidSession(bridge: AndroidCam): CamSession {
  const w = window as unknown as Record<string, unknown>;
  return {
    open({ book }) {
      return new Promise<CamOpen>((resolve) => {
        const timer = setTimeout(() => { delete w.__dwCamOpen; resolve({ ok: false, reason: 'unavailable' }); }, ANSWER_TIMEOUT_MS);
        w.__dwCamOpen = (payload: unknown) => {
          clearTimeout(timer);
          delete w.__dwCamOpen;
          resolve(tidyOpen(payload));
        };
        let accepted = false;
        try { accepted = bridge.open(JSON.stringify({ book })) === true; } catch { accepted = false; }
        if (!accepted) { // 거절(다른 쪽이 쓰는 중 등): 답이 오지 않으니 바로 끝낸다
          clearTimeout(timer);
          delete w.__dwCamOpen;
          resolve({ ok: false, reason: 'unavailable' });
        }
      });
    },
    async frames(cb) {
      const wrapped = (payload: unknown) => cb(tidyFrame(payload));
      w.__dwCamFrame = wrapped;
      return () => { if (w.__dwCamFrame === wrapped) delete w.__dwCamFrame; };
    },
    shoot() {
      return new Promise<CamShot>((resolve, reject) => {
        const timer = setTimeout(() => { delete w.__dwCamShot; reject(new Error('camera shoot timeout')); }, ANSWER_TIMEOUT_MS);
        w.__dwCamShot = (payload: unknown) => {
          clearTimeout(timer);
          delete w.__dwCamShot;
          const s = tidyShot(payload);
          if (s) resolve(s);
          else reject(new Error('camera shot payload'));
        };
        let accepted = false;
        try { accepted = bridge.shoot() === true; } catch { accepted = false; }
        if (!accepted) {
          clearTimeout(timer);
          delete w.__dwCamShot;
          reject(new Error('camera shoot refused'));
        }
      });
    },
    torch(on) { try { bridge.torch(on); } catch { /* 손전등이 안 돼도 촬영은 계속한다 */ } },
    close() {
      delete w.__dwCamOpen;
      delete w.__dwCamFrame;
      delete w.__dwCamShot;
      try { bridge.close(); } catch { /* 그래도 되부름은 거둔다 */ }
    },
  };
}

// ── 아무 다리도 없는 환경(시뮬레이터·데스크톱): 열지 못하는 세션 ──
function unavailableSession(): CamSession {
  return {
    open() { return Promise.resolve({ ok: false, reason: 'unavailable' as const }); },
    frames() { return Promise.resolve(() => {}); },
    shoot() { return Promise.reject(new Error('camera unavailable')); },
    torch() { /* 없다 */ },
    close() { /* 열린 적 없다 */ },
  };
}

/** 지금 환경에서 쓸 카메라 세션을 고른다: 시험 가짜 → Android 다리 → iOS 명령 → 없음. */
export function openCamera(): CamSession {
  const fake = (window as unknown as { __dwCameraFake?: CamSession }).__dwCameraFake;
  if (fake) return fake;
  const bridge = androidCam();
  if (bridge) return androidSession(bridge);
  if (isIos()) return iosSession();
  return unavailableSession();
}

/** 권한 거절 화면의 [설정 열기]. iOS는 Rust 명령, Android는 다리의 openSettings. */
export async function openAppSettings(): Promise<void> {
  const openSettings = androidCam()?.openSettings;
  if (typeof openSettings === 'function') {
    try { openSettings(); return; } catch { /* 아래 invoke로도 시도한다 */ }
  }
  try { await invoke('open_app_settings'); } catch { /* 설정을 못 열어도 화면은 남는다 */ }
}
