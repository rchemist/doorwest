// 내보내기에서 HWP를 바꿀 때 쓰는 엔진(@rhwp/core). studio가 싣는 것과 같은 wasm 파일을 받아 써서
// 묶음에 두 벌 넣지 않는다. 처음 바꿀 때만 올린다.
import type { HwpDocument } from '@rhwp/core';

/** studio 묶음의 wasm 주소(vite.config.ts가 채운다). */
declare const __RHWP_WASM__: string;

let ready: Promise<typeof import('@rhwp/core')> | null = null;

function load(): Promise<typeof import('@rhwp/core')> {
  ready ??= (async () => {
    // 조판이 글자 폭을 묻는다. 엔진을 올리기 전에 둔다.
    const ctx = document.createElement('canvas').getContext('2d')!;
    (globalThis as { measureTextWidth?: unknown }).measureTextWidth = (font: string, text: string): number => {
      ctx.font = font;
      return ctx.measureText(text).width;
    };
    const core = await import('@rhwp/core');
    await core.default({ module_or_path: __RHWP_WASM__ });
    return core;
  })().catch((e) => {
    ready = null;
    throw e;
  });
  return ready;
}

/** `bytes`를 연 문서로 `use`를 돌리고 닫는다. */
export async function withHwpDocument<T>(bytes: Uint8Array, use: (doc: HwpDocument) => T): Promise<T> {
  const core = await load();
  const doc = new core.HwpDocument(bytes);
  try {
    return use(doc);
  } finally {
    doc.free();
  }
}
