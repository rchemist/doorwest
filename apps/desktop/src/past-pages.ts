// 지난 버전을 읽기 전용 쪽 그림으로 보여 준다. 형식마다 쪽을 그리는 길 하나만 둔다
// (새 형식은 openPastPages에 가지 하나를 더한다).
import '../../mobile/src/polyfills'; // PDF.js가 옛 WebKit에서도 돌게
import { getDocument, GlobalWorkerOptions } from 'pdfjs-dist/legacy/build/pdf.mjs';
import type { PDFDocumentProxy } from 'pdfjs-dist';
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import { HwpEditor } from './hwp-editor';
import { isOfficeKind, officeClose, officeOpen, officePagePng } from './office';
import { namespaceIds } from './print';

/** 화면에서 쪽 하나의 너비(app.css `.past-slot`과 같다). */
const PAGE_WIDTH = 794;

export interface PastPages {
  count: number;
  /** i는 0부터. */
  page(i: number): Promise<HTMLElement>;
  close(): void;
}

async function hwpPages(bytes: Uint8Array, name: string, password?: string): Promise<PastPages> {
  // studio는 화면에 붙어 있어야 부팅한다. 보이지 않는 자리에 둔다.
  const editor = new HwpEditor();
  editor.unlock = { password, otherwise: 'fail' };
  const stage = document.createElement('div');
  stage.className = 'past-stage';
  stage.append(editor.container);
  stage.setAttribute('inert', '');
  document.body.append(stage);
  const close = (): void => {
    editor.destroy();
    stage.remove();
  };
  let studio: typeof editor.studioInstance;
  let count = 0;
  try {
    await editor.load(bytes, name);
    studio = editor.studioInstance;
    count = studio ? ((await editor.readShellState()).pageCount ?? 0) : 0;
    if (!studio || count <= 0) throw new Error(editor.locked ? LOCKED : 'unreadable');
  } catch (e) {
    // 어디서 실패하든 숨긴 편집기를 남기지 않는다.
    close();
    throw e;
  }
  return {
    count,
    close,
    async page(i) {
      const text = await studio.getPageSvg(i);
      const root = new DOMParser().parseFromString(text, 'image/svg+xml').documentElement;
      namespaceIds(root, `dw-past-${i}`);
      const sheet = document.createElement('div');
      sheet.className = 'past-page';
      sheet.append(document.importNode(root, true));
      return sheet;
    },
  };
}

async function officePages(bytes: Uint8Array, name: string): Promise<PastPages> {
  const { key, info } = await officeOpen(bytes, name);
  return {
    count: Math.max(1, info.parts),
    close: () => void officeClose(key).catch(() => {}),
    async page(i) {
      const img = document.createElement('img');
      img.src = `data:image/png;base64,${(await officePagePng(key, i + 1)).png}`;
      img.alt = info.partNames[i] ?? String(i + 1);
      const sheet = document.createElement('div');
      sheet.className = 'past-page';
      sheet.append(img);
      return sheet;
    },
  };
}

/** 쪽 그림만 그린다(저장된 칸의 값은 그림에 들어간다). 누를 수 있는 것은 얹지 않는다. */
async function pdfPages(bytes: Uint8Array, password?: string): Promise<PastPages> {
  GlobalWorkerOptions.workerSrc = workerUrl;
  const task = getDocument({ data: bytes.slice(), password });
  const close = (): void => void task.destroy().catch(() => {});
  let pdf: PDFDocumentProxy;
  try {
    pdf = await task.promise;
  } catch (e) {
    close();
    throw (e as { name?: string } | null)?.name === 'PasswordException' ? new Error(LOCKED) : e;
  }
  return {
    count: pdf.numPages,
    close,
    async page(i) {
      const page = await pdf.getPage(i + 1);
      const width = page.getViewport({ scale: 1 }).width;
      const scale = (PAGE_WIDTH * Math.min(window.devicePixelRatio || 1, 2)) / width;
      const viewport = page.getViewport({ scale });
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(1, Math.floor(viewport.width));
      canvas.height = Math.max(1, Math.floor(viewport.height));
      await page.render({ canvas, viewport }).promise;
      const sheet = document.createElement('div');
      sheet.className = 'past-page';
      sheet.append(canvas);
      return sheet;
    },
  };
}

/** 암호가 걸렸는데 지금 문서의 암호로 열리지 않는 PDF. */
export const LOCKED = 'locked';

/** `password`는 지금 열려 있는 문서의 것이다(지난 버전은 대개 같은 암호다). */
export function openPastPages(kind: string, bytes: Uint8Array, name: string, password?: string): Promise<PastPages> {
  if (kind === 'pdf') return pdfPages(bytes, password);
  if (kind === 'hwp' || kind === 'hwpx') return hwpPages(bytes, name, password);
  if (isOfficeKind(kind)) return officePages(bytes, name);
  return Promise.reject(new Error('unsupported'));
}
