// 저장해 둔 서명·도장 목록(이 기기의 localStorage). 폰(sign.ts)과 PC 앱이 같은 형식으로 쓴다.
import type { SignImage } from './sign';
import { STAMP_WIDTH_MM } from './stamp-layout';

const KEY_V1 = 'dw.sign.v1'; // 옛 저장(서명 하나). 옮겨 오는 데만 쓰고 값은 그대로 둔다
// 도장은 같은 목록에 PNG data URL로 들어가되 머리에 표를 달아 서명과 구별한다(놓을 크기가 다르다).
export const STAMP_HEAD = 'data:image/png;dw=stamp;base64,';
const KEY_V2 = 'dw.sign.v2'; // 저장한 서명 목록: PNG data URL JSON 배열, 새 것이 앞
const MAX_SIGNS = 6;

// 저장소 접근이 막힌 환경에서도 그리기 자체는 되어야 한다.
const store = {
  get: (k: string) => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k: string, v: string) => { try { localStorage.setItem(k, v); } catch { /* 기억만 못 한다 */ } },
};

export function dataUrlToBytes(url: string): Uint8Array {
  const bin = atob(url.slice(url.indexOf(',') + 1));
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return bytes;
}

// PNG 헤더(IHDR)의 자연 크기. 이미지 로딩 없이 바로 읽는다.
function pngSize(bytes: Uint8Array): { w: number; h: number } | null {
  if (bytes.length < 24) return null;
  const sig = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  for (let i = 0; i < 8; i++) if (bytes[i] !== sig[i]) return null;
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const w = dv.getUint32(16), h = dv.getUint32(20);
  return w > 0 && h > 0 ? { w, h } : null;
}

// 저장한 서명 하나: 원래 data URL(미리 보기용)과 검사를 마친 문서용 그림.
export type Saved = { url: string; sign: SignImage };

// 저장 값 하나를 검사해 서명으로 만든다(data URL 모양, PNG 헤더, 4px 이상).
function parseSaved(url: string): Saved | null {
  const stamp = url.startsWith(STAMP_HEAD);
  if (!stamp && !url.startsWith('data:image/png;base64,')) return null;
  let bytes: Uint8Array;
  try { bytes = dataUrlToBytes(url); } catch { return null; }
  const size = pngSize(bytes);
  if (!size || size.w < 4 || size.h < 4) return null;
  const sign: SignImage = { bytes, wPx: size.w, hPx: size.h };
  if (stamp) { sign.wMm = STAMP_WIDTH_MM; sign.desc = '도장'; }
  return { url, sign };
}

// v2 목록을 읽는다. 처음 읽을 때 v2가 없으면 v1 서명 하나를 옮겨 온다(v1은 그대로 둔다).
// 깨졌거나 모양이 다른 항목은 조용히 버린다.
export function readList(): Saved[] {
  const raw = store.get(KEY_V2);
  if (raw === null) return migrateV1();
  let urls: unknown;
  try { urls = JSON.parse(raw); } catch { return []; }
  if (!Array.isArray(urls)) return [];
  const list: Saved[] = [];
  for (const u of urls) {
    const s = typeof u === 'string' ? parseSaved(u) : null;
    if (s) list.push(s);
  }
  return list;
}

// v1의 서명을 v2 첫 항목으로 옮겨 적는다. v1을 지우지 않으므로 옛 값은 남는다.
function migrateV1(): Saved[] {
  const old = parseSaved(store.get(KEY_V1) ?? '');
  if (!old) return [];
  store.set(KEY_V2, JSON.stringify([old.url])); // 옮겼음을 기록(나중에 지워도 v1에서 되살아나지 않게)
  return [old];
}

// 새 서명을 제일 앞에 저장한다. 같은 그림은 중복을 없애고, 6개를 넘으면 제일 오래된 것부터 버린다.
export function saveSignUrl(url: string): void {
  const urls = readList().map((s) => s.url).filter((u) => u !== url);
  urls.unshift(url);
  store.set(KEY_V2, JSON.stringify(urls.slice(0, MAX_SIGNS)));
}

export function forgetSignUrl(url: string): void {
  store.set(KEY_V2, JSON.stringify(readList().map((s) => s.url).filter((u) => u !== url)));
}
