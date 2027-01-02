// Office 문서(LibreOfficeKit, src-tauri/src/engine/lok)의 호출 계약. 좌표는 모두 twip(1/1440인치).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { modernOf } from './export-formats';
import type { OfficeInput } from './office-input';

/** 타일 한 변(기기 픽셀). Rust의 TILE_PX와 같다. */
export const TILE_PX = 256;
/** 100%에서 CSS 픽셀 하나의 twip(96dpi). */
export const TWIPS_PER_PX = 15;

export type OfficeKind = 'docx' | 'xlsx' | 'pptx' | 'odt' | 'ods' | 'odp';
const OFFICE_KINDS: readonly string[] = ['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp'];
export const isOfficeKind = (kind: string): kind is OfficeKind => OFFICE_KINDS.includes(kind);
/** Office 편집기가 다루는 형식. 옛 형식(DOC·XLS·PPT)은 이어 저장할 새 형식으로, 나머지는 null. */
export const officeKindOf = (kind: string): OfficeKind | null => (isOfficeKind(kind) ? kind : modernOf(kind));

export type Rect = [x: number, y: number, width: number, height: number];

export interface OfficeInfo {
  docType: 'text' | 'sheet' | 'slides' | 'drawing';
  /** 쪽·시트·슬라이드 수. */
  parts: number;
  /** 지금 시트·슬라이드(글 문서는 0). */
  part: number;
  partNames: string[];
  width: number;
  height: number;
  /** 글 문서의 쪽 자리. */
  pageRects: Rect[];
}

/** 실패하면 오류 코드 글을 던진다. */
export async function officeOpen(bytes: Uint8Array, name: string): Promise<{ key: number; info: OfficeInfo }> {
  return invoke('office_open', bytes, { headers: { 'x-name': encodeURIComponent(name) } });
}
export const officeInfo = (key: number) => invoke<OfficeInfo>('office_info', { key });
export const officeSetPart = (key: number, part: number) => invoke<OfficeInfo>('office_set_part', { key, part });
export const officeSetView = (key: number, tileTwips: number, visible: Rect) =>
  invoke<void>('office_set_view', { key, tileTwips, visible });
export const officeTile = (key: number, part: number, x: number, y: number, twips: number) =>
  invoke<ArrayBuffer>('office_tile', { key, part, x, y, twips });
/** 문서 형식과 내보내기 전용 글 형식. */
export type OfficeExportFormat = OfficeKind | 'csv' | 'txt' | 'html';
export const officeExport = (key: number, format: OfficeExportFormat) => invoke<ArrayBuffer>('office_export', { key, format });
export const officeExportPdf = (key: number, path: string) => invoke<void>('office_export_pdf', { key, path });
/** PDF로 뽑아 운영체제의 인쇄 창을 띄운다. 인쇄하면 true, 취소하면 false. */
export const officePrint = (key: number, pageSized: boolean) => invoke<boolean>('print_office', { key, pageSized });
export const officeClose = (key: number) => invoke<void>('office_close', { key });

export const officeInput = (key: number, inputs: OfficeInput[]) => invoke<void>('office_input', { key, inputs });
export const officeCopy = (key: number) => invoke<{ text: string; html: string }>('office_copy', { key });
export const officePaste = (key: number, mime: 'text/html' | 'text/plain;charset=utf-8', data: string) =>
  invoke<boolean>('office_paste', { key, mime, data });
export const officeValues = (key: number, command: string) => invoke<string>('office_values', { key, command });

/** 에이전트 도구 하나의 결과(src-tauri/src/engine/lok/agent.rs의 Reply). */
export interface OfficeAgentReply {
  content: string;
  applied: boolean;
  undoSteps: number;
  code?: string;
  isError: boolean;
}
export const officeAgent = (key: number, name: string, input: object, apply: boolean) =>
  invoke<OfficeAgentReply>('office_agent', { key, name, input, apply });
const officeRender = (key: number, page: number) => invoke<ArrayBuffer>('office_render', { key, page });

/** 쪽·시트·슬라이드(1부터)의 PNG(base64). */
export async function officePagePng(key: number, page: number): Promise<{ png: string; page: number; pages: number }> {
  const data = await officeRender(key, page);
  const head = new DataView(data, 0, 16);
  const [width, height, shown, pages] = [0, 4, 8, 12].map((at) => head.getUint32(at, true));
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Could not draw the page.');
  ctx.putImageData(new ImageData(new Uint8ClampedArray(data, 16), width, height), 0, 0);
  // 비어 있는 자리(투명)는 흰 종이로.
  ctx.globalCompositeOperation = 'destination-over';
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, width, height);
  return { png: canvas.toDataURL('image/png').split(',')[1], page: shown, pages };
}
export const officeBlank = (format: OfficeKind) => invoke<ArrayBuffer>('office_blank', { format });

export type OfficeEvent = { key: number } & (
  | { kind: 'tiles'; rect: Rect | null }
  | { kind: 'size' }
  | { kind: 'cursor'; rect: Rect | null }
  | { kind: 'cursorVisible'; on: boolean }
  | { kind: 'selection'; rects: Rect[] }
  | { kind: 'cell'; rect: Rect | null }
  | { kind: 'graphic'; rect: Rect | null }
  | { kind: 'state'; text: string }
  | { kind: 'notFound' }
  | { kind: 'part'; part: number }
);

// 문서 이벤트는 한 번만 듣고 키로 나눠 준다. 여는 중(키를 알기 전)에 온 알림은 모아 뒀다 준다.
const handlers = new Map<number, (event: OfficeEvent) => void>();
const backlog = new Map<number, OfficeEvent[]>();
const BACKLOG_LIMIT = 500;
let listening: Promise<unknown> | null = null;

// 엔진 도우미가 죽으면 그 전에 연 문서(번호가 `below`보다 작은 것)는 모두 사라진다.
let goneBelow = 0;
const stoppedHandlers = new Set<() => void>();
export const officeGone = (key: number) => key < goneBelow;

/** 도우미가 죽을 때마다 부른다. 그 문서가 사라졌는지는 `officeGone`으로 가린다. */
export function onOfficeStopped(handler: () => void): () => void {
  stoppedHandlers.add(handler);
  return () => stoppedHandlers.delete(handler);
}

/** 문서를 열기 전에 부른다. */
export async function listenOffice(): Promise<void> {
  listening ??= Promise.all([
    listen<OfficeEvent>('office-doc', ({ payload }) => {
      const handler = handlers.get(payload.key);
      if (handler) return handler(payload);
      const waiting = backlog.get(payload.key) ?? [];
      if (waiting.length < BACKLOG_LIMIT) backlog.set(payload.key, [...waiting, payload]);
    }),
    listen<{ below: number }>('office-engine-stopped', ({ payload }) => {
      goneBelow = Math.max(goneBelow, payload.below);
      backlog.clear();
      for (const handler of [...stoppedHandlers]) handler();
    }),
  ]);
  await listening;
}

export function onOfficeEvent(key: number, handler: (event: OfficeEvent) => void): () => void {
  handlers.set(key, handler);
  for (const event of backlog.get(key) ?? []) handler(event);
  backlog.delete(key);
  return () => handlers.delete(key);
}
