// 작업 사본 파일을 OS 공유 시트(카카오톡·메일 등)로 보낸다.
// Android: MainActivity.onWebViewCreate가 "DoorWestShare"로 붙인 다리(ShareBridge.kt).
// iOS: Rust 명령 share_file이 UIActivityViewController를 띄운다(src-tauri/src/ios.rs).
// 데스크톱·개발 브라우저에는 둘 다 없으므로 false를 돌려 준다.

import { invoke } from '@tauri-apps/api/core';
import { kindOf } from './docs';

type DoorWestShare = {
  shareFile(path: string, mime: string, title: string): boolean;
  shareText?(text: string, title: string): boolean;
};

const MIME_BY_KIND: Record<string, string> = {
  HWP: 'application/x-hwp',
  HWPX: 'application/hwp+zip',
  PDF: 'application/pdf',
  DOCX: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
  XLSX: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
  PPTX: 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
};


/** anchor: iOS 공유 시트가 붙을 자리(보통 공유 단추). 없으면 화면 아래 가운데. Android는 쓰지 않는다. */
export async function shareFile(path: string, name: string, anchor?: DOMRect): Promise<boolean> {
  const bridge = (window as unknown as { DoorWestShare?: DoorWestShare }).DoorWestShare;
  if (bridge?.shareFile) {
    const mime = /\.ics$/i.test(name) ? 'text/calendar' : (MIME_BY_KIND[kindOf(name)] ?? 'application/octet-stream');
    try {
      return bridge.shareFile(path, mime, name) === true;
    } catch {
      return false;
    }
  }
  try {
    const rect = anchor ? [anchor.x, anchor.y, anchor.width, anchor.height] : null;
    return (await invoke<boolean>('share_file', { path, anchor: rect })) === true;
  } catch {
    return false;
  }
}

/** 글 자체를 OS 공유 시트로 보낸다(text/plain). AI 앱은 공유된 글은 받지만 .txt 파일은 받지 않아
 *  파일로 보내면 목록에 나오지 않는다. 다리가 없는 환경(데스크톱·개발 브라우저)은 false. */
export async function shareText(text: string, title: string, anchor?: DOMRect): Promise<boolean> {
  const bridge = (window as unknown as { DoorWestShare?: DoorWestShare }).DoorWestShare;
  if (bridge?.shareText) {
    try {
      return bridge.shareText(text, title) === true;
    } catch {
      return false;
    }
  }
  try {
    const rect = anchor ? [anchor.x, anchor.y, anchor.width, anchor.height] : null;
    return (await invoke<boolean>('share_text', { text, anchor: rect })) === true;
  } catch {
    return false;
  }
}
