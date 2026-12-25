// 인쇄·PDF 내보내기. studio는 embed 프로파일에서 file:print·file:print-to-pdf를
// 등록하지 않으므로(문서 수명주기는 호스트 몫) 앱이 직접 한다.
//
// 흐름: 쪽마다 getPageSvg(print)를 받아 이 문서의 #print-host에 붙이고(화면에는
// 보이지 않고 인쇄 매체에서만 보인다), 네이티브(print_document)가 WKWebView
// 인쇄 작업을 돌린다. 인쇄는 macOS 인쇄 창, PDF는 창 없이 고른 경로에 쓴다.
// 쪽 규칙은 print-pages.ts가 만든다(거기에 빈 쪽이 나지 않는 이유가 있다).
//
// SVG id 이름공간·판형 스냅은 rhwp-studio src/command/print-pages.ts(MIT,
// 우리 포크 https://github.com/rchemist/rhwp)를 옮겨 왔다.
import { invoke } from '@tauri-apps/api/core';
import type { HwpEditor } from './hwp-editor';
import { isWindows } from './platform';
import { pageRules, type PageSizeMm } from './print-pages';

const MM_PER_PX = 25.4 / 96;
// 표준 판형의 변 길이(mm). HWPUNIT 양자화로 297mm가 296.995mm로 오는 것을 되돌린다.
const STANDARD_MM = [148, 182, 210, 215.9, 257, 279.4, 297, 355.6, 364, 420, 431.8];

// 쪽 SVG는 문서 쪽 크기를 정수 pt로 내린 값이다(A4 → 595×841pt). macOS는 1pt 안의 용지를 표준
// 판형으로 바꿔 주지만 WebView2는 받은 값 그대로 쓰므로 Windows에서는 여기서 1pt 안을 맞춘다.
const SNAP_MM = isWindows ? 25.4 / 72 : 0.05;

function snapMm(mm: number): number {
  for (const s of STANDARD_MM) if (Math.abs(mm - s) <= SNAP_MM) return s;
  return mm;
}

function pxToMm(px: number): number {
  return snapMm(Math.round(px * MM_PER_PX * 1000) / 1000);
}

/** 쪽 SVG의 크기(px). width/height 속성, 없으면 viewBox. */
function svgSizePx(root: Element): { w: number; h: number } | null {
  const w = parseFloat(root.getAttribute('width') ?? '');
  const h = parseFloat(root.getAttribute('height') ?? '');
  if (w > 0 && h > 0) return { w, h };
  const vb = (root.getAttribute('viewBox') ?? '').split(/[\s,]+/).map(Number);
  if (vb.length === 4 && vb[2] > 0 && vb[3] > 0) return { w: vb[2], h: vb[3] };
  return null;
}

function escapeRegExp(v: string): string {
  return v.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** 여러 쪽을 한 문서에 붙이면 id가 겹치므로 쪽마다 이름공간을 붙인다. */
export function namespaceIds(root: Element, ns: string): void {
  const map = new Map<string, string>();
  for (const el of [root, ...Array.from(root.querySelectorAll('[id]'))]) {
    const id = el.getAttribute('id');
    if (id) map.set(id, `${ns}-${id}`);
  }
  if (map.size === 0) return;
  const rewrite = (value: string): string => {
    let next = value;
    for (const [from, to] of map) {
      next = next.replace(new RegExp(`url\\((['"]?)#${escapeRegExp(from)}\\1\\)`, 'g'), `url(#${to})`);
      if (next === `#${from}`) next = `#${to}`;
    }
    return next;
  };
  for (const el of [root, ...Array.from(root.querySelectorAll('*'))]) {
    for (const attr of Array.from(el.attributes)) {
      if (attr.name === 'id') {
        const to = map.get(attr.value);
        if (to) el.setAttribute('id', to);
        continue;
      }
      const next = rewrite(attr.value);
      if (next !== attr.value) el.setAttribute(attr.name, next);
    }
  }
}

export type PrintMode = 'print' | 'pdf';

/** 인쇄용 쪽을 #print-host에 깔고 첫 쪽 판형(mm)을 돌려준다. */
async function stagePages(editor: HwpEditor): Promise<PageSizeMm> {
  const studio = editor.studioInstance;
  if (!studio) throw new Error('no-studio');
  const shell = await editor.readShellState();
  const count = shell.pageCount ?? 0;
  if (count <= 0) throw new Error('no-pages');

  const host = document.getElementById('print-host') as HTMLElement;
  host.replaceChildren();
  const rules: string[] = [];
  let first: PageSizeMm | null = null;
  for (let i = 0; i < count; i++) {
    const text = await studio.getPageSvg(i, { profile: 'print' });
    const parsed = new DOMParser().parseFromString(text, 'image/svg+xml');
    if (parsed.querySelector('parsererror')) throw new Error('bad-svg');
    const root = parsed.documentElement;
    const size = svgSizePx(root);
    if (!size) throw new Error('bad-svg');
    const w = pxToMm(size.w);
    const h = pxToMm(size.h);
    first ??= { widthMm: w, heightMm: h };
    const name = `dw-page-${i + 1}`;
    namespaceIds(root, name);
    rules.push(...pageRules(name, { widthMm: w, heightMm: h }));
    const page = document.createElement('div');
    page.className = `print-page ${name}`;
    page.appendChild(document.importNode(root, true));
    host.appendChild(page);
  }
  const style = document.createElement('style');
  style.textContent = rules.join('\n');
  host.prepend(style);
  return first!;
}

/**
 * 인쇄(macOS 인쇄 창) 또는 PDF 저장(pdfPath에 바로 씀).
 * 끝나면 true, 사용자가 취소했거나 실패하면 false.
 */
export async function printDocument(editor: HwpEditor, mode: PrintMode, pdfPath?: string): Promise<boolean> {
  const page = await stagePages(editor);
  // 붙인 SVG가 그려진 뒤에 인쇄 작업을 시작한다. 가려진 창에서는 프레임이 오지 않아 시간으로도 넘어간다
  // (에이전트가 다른 창 뒤에서 PDF를 만들 때).
  await new Promise<void>((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    setTimeout(resolve, 1000);
  });
  const clear = (): void => (document.getElementById('print-host') as HTMLElement).replaceChildren();
  // Windows의 인쇄 미리 보기는 창이 뜨자마자 invoke가 끝난다. 쪽은 창이 닫힐 때 치운다.
  const previews = isWindows && mode === 'print';
  if (previews) window.addEventListener('afterprint', clear, { once: true });
  let shown = false;
  try {
    shown = await invoke<boolean>('print_document', {
      pdfPath: mode === 'pdf' ? pdfPath : null,
      widthMm: page.widthMm,
      heightMm: page.heightMm,
    });
    return shown;
  } finally {
    if (!previews || !shown) clear();
  }
}
