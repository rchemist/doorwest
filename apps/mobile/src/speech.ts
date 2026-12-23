// 소리 내어 읽기의 OS 다리. 읽는 순서·강조는 reader-speak.ts가 맡고, 여기는 "글 하나를 읽어 달라"만 전한다.
// 읽을 언어는 부르는 쪽이 문서 언어(doc-lang.ts)를 BCP-47 태그로 넘긴다. 요청 언어 음성이 없으면 다리가 기본 음성으로
// 대신 읽고 fallback을, 어떤 음성으로도 못 읽으면 nodata를 돌려준다.
// Android: MainActivity가 "DoorWestSpeech"로 붙인 다리(SpeechBridge.kt, TextToSpeech). 결과는 window.__dwSpeech(kind, id)로 온다.
// iOS: Rust 명령 speak·speak_stop·speak_supported(src-tauri/src/ios_speech.rs, AVSpeechSynthesizer). 결과는 Tauri 이벤트 "dw-speech".
// 그 밖(데스크톱·개발 브라우저)은 지원하지 않는다(읽어 주기 단추를 보이지 않는다).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { DocLang } from './doc-lang.ts';

/** start: 읽기 시작 · end: 끝까지 읽음 · error: 읽다 실패 · fallback: 문서 언어 음성이 없어 기본 음성으로 읽기 시작 · nodata: 어떤 음성으로도 못 읽음 */
export type SpeechEvent = { kind: 'start' | 'end' | 'error' | 'fallback' | 'nodata'; id: number };

type DoorWestSpeech = { speak(text: string, rate: number, id: number, lang?: string): boolean; stop(): void };
const bridge = (): DoorWestSpeech | undefined => (window as unknown as { DoorWestSpeech?: DoorWestSpeech }).DoorWestSpeech;

/** 문서 언어를 다리에 넘길 BCP-47 태그. */
const BCP47: Record<DocLang, string> = {
  ko: 'ko-KR', ja: 'ja-JP', 'zh-Hans': 'zh-CN', 'zh-Hant': 'zh-TW', en: 'en-US',
  es: 'es-ES', fr: 'fr-FR', de: 'de-DE', pt: 'pt-BR', vi: 'vi-VN',
};

const listeners = new Set<(e: SpeechEvent) => void>();
const fire = (e: SpeechEvent) => { for (const l of [...listeners]) l(e); };
const KINDS = ['start', 'end', 'error', 'fallback', 'nodata'];
(window as unknown as { __dwSpeech?: (kind: string, id: number) => void }).__dwSpeech = (kind, id) => {
  if (KINDS.includes(kind)) fire({ kind: kind as SpeechEvent['kind'], id: Number(id) });
};

/** iOS 명령으로 읽을 수 있는지(처음 한 번 물어 기억). Android 다리가 있으면 묻지 않는다. */
let nativeSupported: boolean | null = null;
let nativeAsked: Promise<boolean> | null = null;
export function speechProbe(): Promise<boolean> {
  nativeAsked ??= (async () => {
    try {
      nativeSupported = (await invoke<boolean>('speak_supported')) === true;
      if (nativeSupported) await listen<{ kind: string; id: number }>('dw-speech', (ev) => {
        const p = ev.payload;
        if (KINDS.includes(p.kind)) fire({ kind: p.kind as SpeechEvent['kind'], id: Number(p.id) });
      });
    } catch { nativeSupported = false; }
    return nativeSupported === true;
  })();
  return nativeAsked;
}

/** 지금 읽어 줄 수 있는지(동기). iOS는 speechProbe()가 끝난 뒤에 알 수 있다. */
export const speechReady = (): boolean => !!bridge() || nativeSupported === true;

export function onSpeech(cb: (e: SpeechEvent) => void): () => void {
  listeners.add(cb);
  return () => { listeners.delete(cb); };
}

/** 글 하나를 읽어 달라고 한다. rate는 1.0이 보통, lang은 문서 언어(doc-lang.ts가 가린 것). 받아들였는지(false면 error로 본다). */
export async function speak(text: string, rate: number, id: number, lang: DocLang = 'ko'): Promise<boolean> {
  const b = bridge();
  const tag = BCP47[lang];
  try {
    if (b) return b.speak(text, rate, id, tag) === true;
    if (nativeSupported) return (await invoke<boolean>('speak', { text, rate, id, lang: tag })) === true;
  } catch { /* 아래 false */ }
  return false;
}

/** 읽기를 멈춘다(읽는 중이 아니어도 안전). */
export function speakStop(): void {
  const b = bridge();
  try {
    if (b) b.stop();
    else if (nativeSupported) void invoke('speak_stop').catch(() => {});
  } catch { /* 멈추기는 조용히 */ }
}
