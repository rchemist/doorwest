// Rust 문서 저장소(src-tauri/src/store.rs)와 맞춘 호출 계약.
// 내려받기는 원시 바이트(tauri ipc Response → ArrayBuffer), 올리기는 base64로 싼다.
// (Android 웹뷰가 요청 본문으로 바이트를 못 보내는 것과 같은 이유로 저장소 규약을 하나로 유지한다.)
import { invoke } from '@tauri-apps/api/core';
import type { Report } from './compare-text';

/** Rust DocRecord(camelCase 직렬화)와 같은 모양. */
export interface DocRecord {
  id: string;
  path: string;
  name: string;
  kind: 'hwp' | 'hwpx' | 'pdf' | 'docx' | 'xlsx' | 'pptx' | 'odt' | 'ods' | 'odp' | 'doc' | 'xls' | 'ppt' | 'other';
  openedAt: number;
  savedAt: number | null;
}

/** history_list의 한 줄(src-tauri/src/store/history.rs의 Entry). */
export interface HistoryEntry {
  id: string;
  at: number;
  kind: 'original' | 'open' | 'save' | 'ai' | 'restore' | 'before_restore' | 'kept' | 'named';
  name: string | null;
  size: number;
  sameFormat: boolean;
}

// 모바일 앱(apps/mobile/src/docs.ts)과 같은 작은 순수 도우미 — 저장소 규약 공유.
export function toBase64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

export const openDocByPath = (path: string) => invoke<DocRecord>('doc_open_path', { path });

export const readDoc = (id: string) => invoke<ArrayBuffer>('doc_read', { id });

export const saveDoc = (id: string, bytes: Uint8Array, source: 'save' | 'ai' | 'restore') =>
  invoke<void>('doc_save', { id, source, b64: toBase64(bytes) });

/** 파일이 밖에서 바뀌었으면 `changed`·`gone`·`unavailable`로 거절한다. */
export const checkDoc = (id: string) => invoke<void>('doc_check', { id });

/** 원본은 두고 내 내용만 버전에 남긴다. */
export const keepDoc = (id: string, bytes: Uint8Array) => invoke<void>('doc_keep', { id, b64: toBase64(bytes) });

/** 방금 저장이 받은 원본을 새로 보관했는지(한 번만 true). */
export const originalNews = (id: string) => invoke<boolean>('original_news', { id });

export const saveDocAs = (id: string, newPath: string, bytes: Uint8Array, source: 'save' | 'ai') =>
  invoke<DocRecord>('doc_save_as', { id, newPath, source, b64: toBase64(bytes) });

/** 내보낸 사본 쓰기(열린 문서는 그대로). */
export const exportWrite = (path: string, bytes: Uint8Array) =>
  invoke<void>('export_write', { path, b64: toBase64(bytes) });

/** 경로가 없던 새 문서의 첫 저장(파일을 쓰고 연 문서로 등록한다). */
export const saveDocNew = (newPath: string, bytes: Uint8Array, source: 'save' | 'ai') =>
  invoke<DocRecord>('doc_save_new', { newPath, source, b64: toBase64(bytes) });

export const historyList = (id: string) => invoke<HistoryEntry[]>('history_list', { id });
export const historyRead = (id: string, entry: string) => invoke<ArrayBuffer>('history_read', { id, entry });
export const historySave = (id: string, entry: string, newPath: string) =>
  invoke<void>('history_save', { id, entry, newPath });
export const historyName = (id: string, entry: string, name: string) =>
  invoke<void>('history_name', { id, entry, name });
/** bytes가 없으면 파일 내용이다. */
export const historyNameCurrent = (id: string, name: string, bytes?: Uint8Array) =>
  invoke<void>('history_name_current', { id, name, b64: bytes ? toBase64(bytes) : null });
export const historyRestore = (id: string, entry: string, bytes?: Uint8Array) =>
  invoke<string>('history_restore', { id, entry, b64: bytes ? toBase64(bytes) : null });
/** 그 버전과 지금 문서(bytes가 없으면 파일)를 견준다. 실패하면 `{code}`를 던진다. */
export const historyCompare = (id: string, entry: string, bytes?: Uint8Array, password?: string) =>
  invoke<Report>('history_compare', { id, entry, b64: bytes ? toBase64(bytes) : null, password: password ?? null });
export const historyDelete = (id: string, entries: string[]) => invoke<void>('history_delete', { id, entries });

export const recentList = () => invoke<DocRecord[]>('recent_list');

export const recentRemove = (id: string) => invoke<void>('recent_remove', { id });

/** 부팅 때 웹 화면이 부른다. 웹뷰가 뜨기 전에 들어온 열기 요청(Finder·끌어 놓기)을 몰아 준다. */
export const pendingOpenPaths = () => invoke<string[]>('pending_open_paths');

/** 사이드바 열기 버튼: 지원 형식만 걸러 보여 주는 시스템 열기 패널. 고른 파일 경로들. */
export const pickOpen = () => invoke<string[]>('open_dialog');

/** 다른 이름으로 저장 패널. 고른 자리(없으면 null). */
/** `dir`: 패널이 처음 열 폴더(문서가 있는 폴더). 저장한 적 없는 문서는 생략한다. */
/** `ext`를 주면 그 확장자만 고를 수 있다. */
export const pickSavePath = (name: string, dir?: string, ext?: string) =>
  invoke<string | null>('save_dialog', { name, dir, ext });

/** PDF로 내보낼 경로를 묻는다(취소면 null). */
export const pickPdfPath = (name: string, dir?: string) => invoke<string | null>('pdf_save_dialog', { name, dir });

/** PDF 바이트를 OS 인쇄 창으로 보낸다. */
export const printPdfBytes = (bytes: Uint8Array) => invoke<boolean>('print_pdf_bytes', { b64: toBase64(bytes) });

/** 저장하지 않은 탭이 있는지 네이티브에 알린다(창 닫기 물음 판정). */
export const setUnsaved = (any: boolean) => invoke<void>('set_unsaved', { any: any ?? false });

/** 저장 여부를 이미 정했을 때 창을 그대로 닫는다(CloseRequested를 다시 묻지 않는다). */
export const forceCloseWindow = () => invoke<void>('close_window');
