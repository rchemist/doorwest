// 최근 문서: 문서 하나당 앱 폴더 안 작업 사본 하나(docs/<id>/). Rust 명령을 포장하고,
// 목록 표시에 쓰는 순수 도우미를 함께 둔다.
import { invoke } from '@tauri-apps/api/core';
import { getLocale, intlLocale, t } from './i18n.ts';

export type DocMeta = {
  id: string;
  name: string;
  /** "share" 공유·연결 프로그램으로 받음 · "picker" 앱 안에서 파일을 골라 열음 */
  source: 'share' | 'picker';
  opened_at: number;
  modified_at: number;
  size: number;
  /** 홈 위 즐겨찾기 칸에 보여 줄 문서인지. 예전 메타에는 이 필드가 없다(없으면 false로 본다). */
  favorite?: boolean;
  /** 이 문서가 속한 폴더의 id. 없거나 폴더가 지워졌으면 맨 위다(그때는 값 자체가 없다). */
  folder?: string;
  /** 썸네일(docs/<id>/thumb.jpg)을 만든 때(ms). 없으면 아직 썸네일이 없다. */
  thumb?: number;
};

/** incoming/에 받아 둔 문서를 새 문서로 옮긴다. 받은 것이 없으면 null. */
export const importIncoming = () => invoke<DocMeta | null>('import_incoming');

// Android 웹뷰는 IPC로 바이트를 그대로 못 보내므로(요청 본문이 Rust까지 안 감) base64로 싼다.
export function toBase64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

export const importBytes = (name: string, bytes: Uint8Array) =>
  invoke<DocMeta>('import_bytes', { name, b64: toBase64(bytes) });

export const listDocs = () => invoke<DocMeta[]>('list_docs');

export const readDoc = (id: string) => invoke<ArrayBuffer>('read_doc', { id });

export const saveDoc = (id: string, bytes: Uint8Array) =>
  invoke<string>('save_doc', { id, b64: toBase64(bytes) });

/** 다른 앱으로 보낼 사본(원래 파일 이름)의 경로. */
export const shareCopy = (id: string, name?: string) => invoke<string>('share_copy', { id, name: name ?? null });
/** 작업 사본과 다른 바이트(가린 사본 등)를 보낼 파일로 쓴다. 작업 사본은 바뀌지 않는다. */
export const shareBytes = (name: string, bytes: Uint8Array) => invoke<string>('share_bytes', { name, b64: toBase64(bytes) });
/** 보내려고 만든 파일(out/ 안)의 바이트. 사본 붙이기가 PDF 뒤에 쪽을 덧붙이기 전에 읽는다. */
export const outRead = (path: string) => invoke<ArrayBuffer>('out_read', { path });
export const docEdited = (id: string) => invoke<boolean>('doc_edited', { id }).catch(() => false);

export const deleteDoc = (id: string) => invoke<void>('delete_doc', { id });

/** 문서의 즐겨찾기를 넣거나 뺀다. meta.json의 favorite 필드에 남아 앱을 다시 켜도 유지된다. */
export const setFavorite = (id: string, on: boolean) => invoke<void>('set_favorite', { id, on });

// ── 폴더와 썸네일 ──────────────────────────────────────

export type Folder = {
  id: string;
  name: string;
  /** 상위 폴더의 id. null이면 맨 위. */
  parent: string | null;
  created_at: number;
};

/** 폴더·썸네일 명령이 규칙을 어겼을 때 거절 값 {kind}의 종류. */
export type StoreErrorKind =
  | 'name_empty'
  | 'name_too_long'
  | 'name_taken'
  | 'cycle'
  | 'not_found'
  | 'bad_image'
  | 'too_large'
  | 'io';

const STORE_ERROR_KINDS: readonly StoreErrorKind[] = [
  'name_empty',
  'name_too_long',
  'name_taken',
  'cycle',
  'not_found',
  'bad_image',
  'too_large',
  'io',
];

/** invoke가 거절한 값에서 {kind}를 뽑는다. 모양이 다르면 null. */
export function storeErrKind(e: unknown): StoreErrorKind | null {
  const kind = (e as { kind?: unknown } | null)?.kind;
  return typeof kind === 'string' && STORE_ERROR_KINDS.includes(kind as StoreErrorKind) ? (kind as StoreErrorKind) : null;
}

/** 맨 위 폴더 목록(저장 순서). 화면의 정렬은 웹이 한다. */
export const listFolders = () => invoke<Folder[]>('list_folders');

/** 새 폴더를 만든다. parent가 null이면 맨 위. 이름 규칙(공백을 떼고 1~40자, 같은 부모 아래 같은 이름 금지)은 Rust가 지킨다. */
export const createFolder = (name: string, parent: string | null) => invoke<Folder>('create_folder', { name, parent });

/** 폴더 이름을 바꾼다. */
export const renameFolder = (id: string, name: string) => invoke<Folder>('rename_folder', { id, name });

/** 폴더 여러 개를 한 부모 아래로 옮긴다. parent가 null이면 맨 위. 자기 자신·하위로는 cycle 오류. */
export const moveFolders = (ids: string[], parent: string | null) => invoke<void>('move_folders', { ids, parent });

/**
 * 폴더를 지운다. withDocs가 false면 바로 아래 폴더·문서는 지워진 폴더의 상위로
 * 올라가고, true면 하위 나무의 폴더와 문서를 모두 지운다(문서 되돌리기는 이 호출을
 * 미루어 웹이 처리한다).
 */
export const deleteFolder = (id: string, withDocs: boolean) => invoke<void>('delete_folder', { id, withDocs });

/** 문서 여러 개를 한 폴더로 옮긴다. folder가 null이면 맨 위. */
export const moveDocs = (ids: string[], folder: string | null) => invoke<void>('move_docs', { ids, folder });

/** 문서 첫 쪽의 썸네일(JPEG)을 저장한다. 200KB까지, JPEG 바이트가 아니면 거절한다. */
export const saveThumb = (id: string, bytes: Uint8Array) => invoke<void>('save_thumb', { id, b64: toBase64(bytes) });

// Rust read_thumb는 IPC로 base64를 돌려주고, 여기서 바이트로 풀어 준다(그림을 바로
// Blob으로 만들 수 있게).
const fromBase64 = (b64: string): Uint8Array => {
  const s = atob(b64);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
};

/** 문서의 썸네일을 읽는다. 없으면 null. */
export const readThumb = async (id: string): Promise<Uint8Array | null> => {
  const b64 = await invoke<string | null>('read_thumb', { id });
  return b64 ? fromBase64(b64) : null;
};

// ── 목록 표시 ────────────────────────────────────────────────

export type DocKind = 'HWP' | 'HWPX' | 'PDF' | 'DOCX' | 'XLSX' | 'PPTX' | 'DOC' | 'XLS' | 'PPT' | '?';

/** 확장자로 정한 문서 종류. 모르는 확장자는 '?'(엔진에 넘기지 않고 "아직 열 수 없는 형식"으로 알린다). */
export const kindOf = (name: string): DocKind => {
  const m = /\.([a-z0-9]+)$/.exec(name.toLowerCase());
  switch (m?.[1]) {
    case 'hwp': return 'HWP';
    case 'hwpx': return 'HWPX';
    case 'pdf': return 'PDF';
    case 'docx': return 'DOCX';
    case 'xlsx': return 'XLSX';
    case 'pptx': return 'PPTX';
    case 'doc': return 'DOC';
    case 'xls': return 'XLS';
    case 'ppt': return 'PPT';
    default: return '?';
  }
};

/** 바이트열 안에 UTF-16LE로 쓴 이름이 있는지(OLE 디렉터리 항목 이름). */
function hasName(b: Uint8Array, name: string): boolean {
  const n = name.length * 2;
  const first = name.charCodeAt(0);
  for (let i = 0; i + n <= b.length; i++) {
    if (b[i] !== first || b[i + 1] !== 0) continue;
    let k = 2;
    while (k < n && b[i + k] === name.charCodeAt(k >> 1) && b[i + k + 1] === 0) k += 2;
    if (k >= n) return true;
  }
  return false;
}

/**
 * 확장자가 없거나 틀린 파일(메신저가 이름을 바꿔 보낸 경우 등)의 종류를 내용 첫머리로 짐작한다.
 * OLE 복합 문서(HWP·옛 DOC·XLS·PPT)는 안의 스트림 이름으로, HWPX·DOCX·XLSX·PPTX는 ZIP 안의 경로 이름으로 가린다. 모르면 null.
 */
export function sniffKind(b: Uint8Array): DocKind | null {
  const head = (n: number) => String.fromCharCode(...b.subarray(0, n));
  if (head(5) === '%PDF-') return 'PDF';
  // OLE 복합 문서: 안의 스트림 이름으로 가린다(HWP는 FileHeader, 옛 Word는 WordDocument, 옛 Excel은 Workbook,
  // 옛 PowerPoint는 PowerPoint Document). 이름은 UTF-16이라 바이트 열로 찾는다. 모르면 HWP로 보고 엔진에 맡긴다.
  if (b[0] === 0xd0 && b[1] === 0xcf && b[2] === 0x11 && b[3] === 0xe0) {
    if (hasName(b, 'FileHeader')) return 'HWP';
    if (hasName(b, 'WordDocument')) return 'DOC';
    if (hasName(b, 'PowerPoint Document')) return 'PPT';
    if (hasName(b, 'Workbook')) return 'XLS';
    return 'HWP';
  }
  if (head(2) !== 'PK') return null;
  const t = new TextDecoder('latin1').decode(b.subarray(0, Math.min(b.length, 256 * 1024)));
  if (t.includes('application/hwp+zip') || t.includes('Contents/section')) return 'HWPX';
  if (t.includes('word/')) return 'DOCX';
  if (t.includes('xl/')) return 'XLSX';
  if (t.includes('ppt/')) return 'PPTX';
  return null;
}

/** 목록 정렬과 표시가 같은 기준을 쓰는 "마지막으로 손댄 시각". */
export const touchedAt = (meta: DocMeta) => Math.max(meta.modified_at, meta.opened_at);

const dayStart = (t: number) => {
  const d = new Date(t);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
};

/** "오늘 14:20" · "어제" · "그저께" · "3월 5일" · "2025년 12월 30일" */
export function timeLabel(ts: number, now: number): string {
  const days = Math.round((dayStart(now) - dayStart(ts)) / 86_400_000);
  const d = new Date(ts);
  if (days <= 0) {
    const hh = String(d.getHours()).padStart(2, '0');
    const mm = String(d.getMinutes()).padStart(2, '0');
    return t("오늘 {hm}", { hm: `${hh}:${mm}` });
  }
  if (days === 1) return t("어제");
  if (days === 2) return t("그저께");
  if (getLocale() !== 'ko') {
    return d.getFullYear() === new Date(now).getFullYear()
      ? new Intl.DateTimeFormat(intlLocale(), { month: 'short', day: 'numeric' }).format(d)
      : new Intl.DateTimeFormat(intlLocale(), { year: 'numeric', month: 'short', day: 'numeric' }).format(d);
  }
  if (d.getFullYear() === new Date(now).getFullYear()) return `${d.getMonth() + 1}월 ${d.getDate()}일`;
  return `${d.getFullYear()}년 ${d.getMonth() + 1}월 ${d.getDate()}일`;
}

/** 행 부제: 고친 문서는 "고침", 처음 열 때는 어디서 왔는지. */
export function subLine(meta: DocMeta, now: number): string {
  const label = meta.modified_at > meta.opened_at ? t("고침") : meta.source === 'picker' ? t("고른 문서") : t("받은 문서");
  return `${label} · ${timeLabel(touchedAt(meta), now)}`;
}
