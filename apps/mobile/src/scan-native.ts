// 종이 스캔의 기기 쪽 기능: 쪽 글자 인식(OCR)과 휜 종이 펴기.
// iOS는 Rust 명령 scan_ocr(Vision)이, Android는 다리(window.DoorWestScan, ML Kit)가 읽는다. 둘 다 기기 안에서만 처리한다.
// 못 읽는 기기·실패는 빈 목록이고, 화면(scan.ts)으로 예외가 나가지 않는다.
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/** 인식한 글 한 줄. 좌표는 쪽 이미지 기준 0~1, 왼쪽 위가 원점, 읽는 순서대로. */
export type OcrLine = { text: string; x: number; y: number; w: number; h: number };

/** iOS 기기인지. scan.ts와 같은 규칙(iPadOS가 데스크톱 사이트로 보일 때는 Macintosh + 터치). */
const isIos = (): boolean =>
  /iPhone|iPad|iPod/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

/** Android 다리(ScanBridge.kt)의 글자 인식. true를 돌려주면 답이 `window.__dwOcrDone(id, json)`으로 온다. */
type OcrBridge = { ocr(id: number, path: string): boolean };
const ocrBridge = (): OcrBridge | undefined => {
  const bridge = (window as unknown as { DoorWestScan?: { ocr?: unknown } }).DoorWestScan;
  return typeof bridge?.ocr === 'function' ? (bridge as OcrBridge) : undefined;
};

/** Android 다리의 답을 기다리는 시간(ms). 지나면 빈 목록으로 끝낸다(진행 카드가 멈춰 서지 않게). */
const OCR_TIMEOUT_MS = 20_000;

type Waiting = { resolve: (lines: OcrLine[]) => void; timer: ReturnType<typeof setTimeout> };
/** 요청 번호 → 기다리는 곳. 번호가 있어 늦게 온 답이 다른 쪽의 답으로 넘어가지 않는다. */
const waiting = new Map<number, Waiting>();
let nextId = 1;

/** 네이티브가 준 값을 계약대로 다듬는다: 빈 글·숫자가 아닌 좌표·넓이나 높이가 없는 줄은 빼고,
 * 상자가 쪽 밖으로 나가면 0~1 안으로 자른다. 끝에 읽는 순서로 줄 세운다. */
function tidy(raw: unknown): OcrLine[] {
  let list: unknown = raw;
  if (typeof raw === 'string') {
    try { list = JSON.parse(raw); } catch { return []; }
  }
  if (!Array.isArray(list)) return [];
  const out: OcrLine[] = [];
  for (const item of list) {
    if (!item || typeof item !== 'object') continue;
    const { text, x, y, w, h } = item as Record<string, unknown>;
    if (typeof text !== 'string' || text.trim() === '') continue;
    if (![x, y, w, h].every((n) => typeof n === 'number' && Number.isFinite(n))) continue;
    const X = Math.min(Math.max(x as number, 0), 1);
    const Y = Math.min(Math.max(y as number, 0), 1);
    const W = Math.min(w as number, 1 - X);
    const H = Math.min(h as number, 1 - Y);
    if (W <= 0 || H <= 0) continue;
    out.push({ text: text.trim(), x: X, y: Y, w: W, h: H });
  }
  return readingOrder(out);
}

/** 읽는 순서(위→아래, 왼쪽→오른쪽)로 줄 세운다. 줄의 윗변이 지나간 묶음의 맨 아래보다 아래에 있으면 새 묶음이다
 * (조금 삐뚤어진 같은 줄은 한 묶음으로 남는다). 두 단으로 짠 쪽은 단을 가리지 않고 위에서부터 읽는다. */
function readingOrder(lines: OcrLine[]): OcrLine[] {
  const rows: OcrLine[][] = [];
  let bottom = 0; // 지나간 묶음의 맨 아래
  for (const line of [...lines].sort((a, b) => a.y - b.y || a.x - b.x)) {
    const last = rows[rows.length - 1];
    if (!last || line.y >= bottom) rows.push([line]);
    else last.push(line);
    bottom = Math.max(bottom, line.y + line.h);
  }
  return rows.flatMap((row) => row.sort((a, b) => a.x - b.x));
}

/**
 * `scan-tmp` 안 JPEG 한 쪽의 글줄을 기기 안에서 읽는다. 못 읽는 기기·실패·시간이 다 된 요청은 빈 목록(던지지 않는다).
 * Android는 다리에 요청 번호를 붙여 맡기고 `window.__dwOcrDone(id, json)`으로 답을 받는다.
 */
export async function ocrPage(path: string): Promise<OcrLine[]> {
  try {
    const bridge = ocrBridge();
    if (bridge) return await androidOcr(bridge, path);
    if (!isIos()) return [];
    return tidy(await invoke<unknown>('scan_ocr', { path }));
  } catch {
    return [];
  }
}

function androidOcr(bridge: OcrBridge, path: string): Promise<OcrLine[]> {
  return new Promise<OcrLine[]>((resolve) => {
    (window as unknown as { __dwOcrDone: (id: number, payload: unknown) => void }).__dwOcrDone = ocrDone;
    const id = nextId++;
    const timer = setTimeout(() => { waiting.delete(id); resolve([]); }, OCR_TIMEOUT_MS);
    waiting.set(id, { resolve, timer });
    let accepted = false;
    try { accepted = bridge.ocr(id, path) === true; } catch { accepted = false; }
    if (!accepted) { // 거절(경로 밖·파일 없음·읽기 실패): 답이 오지 않으니 바로 끝낸다
      clearTimeout(timer);
      waiting.delete(id);
      resolve([]);
    }
  });
}

/** 다리가 부르는 함수(Android). 시간이 다 돼 이미 끝낸 요청의 답은 받지 않는다. */
function ocrDone(id: number, payload: unknown): void {
  const w = waiting.get(id);
  if (!w) return;
  waiting.delete(id);
  clearTimeout(w.timer);
  w.resolve(tidy(payload));
}

/** 펴기 방식: 기본(S, 글줄 세로 재배치) · 정밀(UVDoc 그물 → S). 정밀은 받은 모델이 있어야 한다. */
export type DewarpMode = 'basic' | 'precise';

/** `scan-tmp` 안 JPEG 한 쪽의 휜 종이를 편 새 JPEG 경로(`scan-tmp` 안). 못 하면 null(원본을 쓴다).
 * iOS·Android 양쪽에서 Rust 명령 `scan_dewarp`가 처리한다. 정밀이 실패한 쪽은 Rust가 기본으로 내려가고, 그것도 못 하면 null.
 * framed: 사진이 쪽 가장자리에 딱 맞게 잘린 그림인지(기본 true). 정밀(UVDoc)은 모서리를 자동으로 잡은 쪽의
 * **원본 사진**을 `framed=false`로 펴고(자른 쪽은
 * 남은 배경을 `extend_to_frame`이 쪽 안으로 끌어 들인다), `framed=true`는 쪽에 맞게 자른 그림(모서리 고침·OS
 * 스캐너 쪽)에만 준다. 어느 쪽을 넣을지는 scan-review.ts `dewarpAll`이 정한다. */
export async function dewarpPage(path: string, mode: DewarpMode = 'basic', framed = true): Promise<string | null> {
  try {
    return await invoke<string | null>('scan_dewarp', { path, precise: mode === 'precise', framed });
  } catch {
    return null;
  }
}

/** 정밀 펴기 모델 상태. installed는 해시까지 맞는 파일이 앱 폴더에 있을 때만 true. */
export type PreciseModelStatus = { installed: boolean; bytes: number };

/** 정밀 펴기 모델이 받아져 있는지. 못 알아내면 없음으로 본다. */
export async function preciseModelStatus(): Promise<PreciseModelStatus> {
  try {
    return await invoke<PreciseModelStatus>('dewarp_model_status');
  } catch {
    return { installed: false, bytes: 0 };
  }
}

/** 정밀 펴기 모델을 받는다(진행은 onProgress(받은 바이트, 전체 바이트)). 해시가 맞게 다 받았으면 true, 실패·끊김이면 false. */
export async function preciseModelDownload(onProgress: (got: number, total: number) => void): Promise<boolean> {
  let unlisten: UnlistenFn | null = null;
  try {
    unlisten = await listen<{ got: number; total: number }>('dewarp-model-progress', (ev) => {
      onProgress(ev.payload.got, ev.payload.total);
    });
  } catch { /* Tauri 밖(개발 브라우저): 아래 invoke도 실패해 false가 된다 */ }
  try {
    return await invoke<boolean>('dewarp_model_download');
  } catch {
    return false;
  } finally {
    unlisten?.();
  }
}

/** 받은 정밀 펴기 모델을 지운다. */
export async function preciseModelDelete(): Promise<void> {
  try {
    await invoke('dewarp_model_delete');
  } catch { /* 없으면 없는 대로 둔다 */ }
}
