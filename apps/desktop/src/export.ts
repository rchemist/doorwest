// 내보내기·다른 이름으로 저장의 흐름: 형식 고르기 → 빠지는 것 알리기 → 자리 고르기 → 쓰기.
// 내보내기는 열린 문서와 그 경로를 바꾸지 않는다. 에이전트(MCP)도 exportTab을 함께 쓴다.
import { invoke } from '@tauri-apps/api/core';

import { busy, chooseDialog, confirmDialog, notice } from './dialog';
import { LOSS_TEXT, type Loss } from './convert-losses';
import {
  exportFormats,
  familyOf,
  isCross,
  keepsPassword,
  LABELS,
  lossNotes,
  modernOf,
  pagePaths,
  saveAsFormats,
  targetPath,
  withExtension,
  type ExportFormat,
} from './export-formats';
import { toHtml, toHwpFormat, toText, type Converted } from './hwp-convert';
import { HwpEditor } from './hwp-editor';
import { pageSvgStudio } from './hwp-sdk';
import { t, tx } from './i18n';
import type { OfficeExportFormat } from './office';
import { OfficeEditor } from './office-editor';
import { folderOf } from './platform';
import { printDocument } from './print';
import { withHwpDocument } from './rhwp-core';
import { SaveCancelled, type SaveIntent } from './save-protection';
import { exportWrite, pickSavePath } from './store';
import type { Tab, TabBar } from './tabs';

/** 쪽 그림의 배율(화면 96dpi의 2배). */
const IMAGE_SCALE = 2;

function fromBase64(b64: string): Uint8Array {
  return Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
}

function toBase64(bytes: Uint8Array): string {
  let text = '';
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
}

/** HWP↔DOCX: crates/dw-convert의 명령으로 바꾼다. */
async function crossConvert(command: string, bytes: Uint8Array): Promise<Converted & { losses: Loss[] }> {
  const out = await invoke<{ b64: string; report: string }>(command, { b64: toBase64(bytes) });
  const { losses } = JSON.parse(out.report) as { losses: Loss[] };
  return { bytes: fromBase64(out.b64), lost: 0, losses };
}

/**
 * 편집기의 지금 내용을 `format`의 바이트로(PDF·쪽 그림 밖). 암호 문서를 HWP·HWPX로 바꾸면 암호를
 * 걸어 돌려준다. 그 밖의 형식은 암호 없는 내용이므로 부르는 쪽이 먼저 묻는다(leavesUnlocked).
 */
async function convert(tab: Tab, format: ExportFormat, intent: SaveIntent | null): Promise<Converted & { losses?: Loss[] }> {
  const editor = tab.editor;
  if (editor instanceof OfficeEditor) {
    if (isCross(tab.record.kind, format)) return crossConvert('convert_docx_to_hwpx', await editor.exportBytes());
    return { bytes: await editor.convert(format as OfficeExportFormat), lost: 0 };
  }
  if (!(editor instanceof HwpEditor)) throw new Error('unsupported');
  const plain = await editor.plainBytes();
  if (format === 'docx') return crossConvert('convert_hwp_to_docx', plain);
  const out = await withHwpDocument(plain, (doc) => {
    if (format === 'hwp' || format === 'hwpx') return toHwpFormat(doc, format);
    const text = format === 'txt' ? toText(doc) : toHtml(doc, tab.record.name);
    return { bytes: new TextEncoder().encode(text), lost: 0 };
  });
  // intent가 null이면 빠지는 수만 센다(쓸 바이트는 저장이 따로 만든다).
  if (intent === null || !keepsPassword(format) || !(await editor.needsPassword())) return out;
  // 바꾸며 빠지는 수는 메모리의 평문으로 세고, 쓸 바이트는 편집기가 잠가 만든다.
  return { bytes: await editor.exportBytes(`locked.${format}`, intent), lost: out.lost };
}

/** 암호 문서를 암호가 걸리지 않는 형식으로 쓰려 한다. */
export async function leavesUnlocked(tab: Tab, format: ExportFormat): Promise<boolean> {
  return tab.editor instanceof HwpEditor && !keepsPassword(format) && (await tab.editor.needsPassword());
}

/** 암호가 빠지는 파일을 만들어도 되는지 사람에게 묻는다. */
export async function confirmUnlocked(tab: Tab, format: ExportFormat): Promise<boolean> {
  if (!(await leavesUnlocked(tab, format))) return true;
  const choice = await confirmDialog({
    title: t('암호가 걸린 문서입니다'),
    message: tx('{format} 파일에는 암호가 걸리지 않습니다. 누구나 열 수 있는 파일을 만들까요?', {
      format: t(LABELS[format]),
    }),
    buttons: [t('암호 없이 만들기'), t('취소')],
  });
  return choice === 0;
}

/** SVG 한 쪽을 흰 종이 PNG로. */
async function svgToPng(svg: string): Promise<Uint8Array> {
  const image = new Image();
  image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  await image.decode();
  const canvas = document.createElement('canvas');
  canvas.width = Math.round(image.naturalWidth * IMAGE_SCALE);
  canvas.height = Math.round(image.naturalHeight * IMAGE_SCALE);
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('canvas');
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
  return fromBase64(canvas.toDataURL('image/png').split(',')[1]);
}

interface Pages {
  count: number;
  /** 0부터. */
  png(index: number): Promise<Uint8Array>;
}

async function pagesOf(tab: Tab): Promise<Pages> {
  const editor = tab.editor;
  if (editor instanceof OfficeEditor) {
    const first = await editor.renderPage(1);
    return {
      count: first.pages,
      png: async (i) => fromBase64((i === 0 ? first : await editor.renderPage(i + 1)).png),
    };
  }
  const studio = editor instanceof HwpEditor ? editor.studioInstance : null;
  if (!editor || !studio) throw new Error('unsupported');
  const count = (await (editor as HwpEditor).readShellState()).pageCount ?? 0;
  if (count <= 0) throw new Error('no-pages');
  return {
    count,
    png: async (i) => {
      const svg = await pageSvgStudio(studio, i);
      if (!svg) throw new Error('bad-svg');
      return svgToPng(svg);
    },
  };
}

async function writePdf(tab: Tab, path: string): Promise<void> {
  if (tab.editor instanceof OfficeEditor) return tab.editor.exportPdf(path);
  if (!(tab.editor instanceof HwpEditor)) throw new Error('unsupported');
  if (!(await printDocument(tab.editor, 'pdf', path))) throw new Error('pdf-failed');
}

/**
 * 쓰려는 자리에 있는 파일과 그 파일을 연 탭. 저장 창이 준 경로는 링크·대소문자가 문서 기록과
 * 다를 수 있어 실제 경로로 풀어 견준다.
 */
export async function resolveTarget(tabs: TabBar, path: string): Promise<{ existing: string | null; open: Tab | null }> {
  const existing = await invoke<string | null>('mcp_existing_path', { path });
  return { existing, open: existing === null ? null : tabs.findByPath(existing) };
}

/**
 * 저장 창으로 고른 뒤의 확인. 열린 문서의 파일(`own`은 빼고)이면 알리고 그만둔다. 창이 묻지
 * 않은 자리(`asked`가 아닌 것)에 있는 파일은 덮어쓸지 묻는다. 써도 되면 true.
 */
async function mayWrite(tabs: TabBar, paths: string[], asked: string | null, own: Tab | null): Promise<boolean> {
  const taken: string[] = [];
  for (const path of paths) {
    const { existing, open } = await resolveTarget(tabs, path);
    if (open && open !== own) {
      notice(t('열려 있는 문서의 파일에는 쓸 수 없습니다. 다른 이름을 고르세요'));
      return false;
    }
    if (existing !== null && path !== asked) taken.push(path);
  }
  if (taken.length === 0) return true;
  const choice = await confirmDialog({
    title: tx('이미 있는 파일 {n}개를 덮어쓸까요?', { n: taken.length }),
    message: taken.join('\n'),
    buttons: [t('덮어쓰기'), t('취소')],
  });
  return choice === 0;
}

/**
 * `tab`을 `format`으로 `path`에 쓴다. 쪽 그림은 여러 쪽이면 `pagePaths`의 자리들에 쓴다.
 * `ready`를 주면 그 바이트를 쓴다(형식 바꾸기를 이미 해 둔 경우). 쓴 경로들을 돌려준다.
 */
export async function exportTab(tab: Tab, format: ExportFormat, path: string, ready?: Uint8Array): Promise<string[]> {
  if (format === 'pdf') {
    await writePdf(tab, path);
    return [path];
  }
  if (format === 'png') {
    const pages = await pagesOf(tab);
    const paths = pagePaths(path, pages.count);
    for (let i = 0; i < paths.length; i += 1) await exportWrite(paths[i], await pages.png(i));
    return paths;
  }
  await exportWrite(path, ready ?? (await convert(tab, format, { interactive: true })).bytes);
  return [path];
}

/** 에이전트가 쓸 경로를 미리 안다(덮어쓰기 확인용). */
export async function exportPaths(tab: Tab, format: ExportFormat, path: string): Promise<string[]> {
  return format === 'png' ? pagePaths(path, (await pagesOf(tab)).count) : [path];
}

/**
 * 바꾸면서 빠지는 것: 형식마다 정해진 것, 엔진이 센 것(HWP↔HWPX), 변환 보고(HWP↔DOCX).
 * `ready`는 그 보고를 만든 바이트라, 알린 그대로를 쓴다.
 */
export async function conversionLosses(
  tab: Tab,
  format: ExportFormat,
  intent: SaveIntent | null = { interactive: true },
): Promise<{ notes: string[]; lost: number; ready?: Uint8Array; losses?: Loss[] }> {
  const notes = lossNotes(tab.record.kind, format).map((n) => t(n));
  const counted = familyOf(tab.record.kind) === 'hwp' && keepsPassword(format) && format !== tab.record.kind;
  if (!counted && !isCross(tab.record.kind, format)) return { notes, lost: 0 };
  const { bytes, lost, losses } = await convert(tab, format, intent);
  if (lost > 0) notes.push(tx('새 형식에 담지 못하는 요소 {n}개는 빠집니다', { n: lost }));
  for (const loss of losses ?? []) {
    const text = LOSS_TEXT[loss.code];
    notes.push(`${text ? t(text) : loss.what} (${loss.count})`);
  }
  return { notes, lost, ready: bytes, losses };
}

async function confirmLosses(notes: string[], format: ExportFormat): Promise<boolean> {
  if (notes.length === 0) return true;
  const choice = await confirmDialog({
    title: tx('{format}(으)로 바꾸면 달라지는 것', { format: t(LABELS[format]) }),
    message: notes.join('\n'),
    buttons: [t('계속'), t('취소')],
  });
  return choice === 0;
}

const options = (formats: ExportFormat[]) => formats.map((value) => ({ value, label: t(LABELS[value]) }));

/** 파일 › 내보내기: 사본을 만든다. */
export async function runExport(tab: Tab, tabs: TabBar): Promise<void> {
  const formats = exportFormats(tab.record.kind);
  if (formats.length === 0) {
    notice(t('이 형식은 곧 지원할 예정입니다'));
    return;
  }
  const format = await chooseDialog({ title: t('내보내기'), options: options(formats), confirm: t('다음') });
  if (!format) return;
  let done: (() => void) | null = null;
  try {
    if (!(await confirmUnlocked(tab, format))) return;
    done = busy(t('내보내는 중'));
    const { notes, ready } = await conversionLosses(tab, format);
    done();
    if (!(await confirmLosses(notes, format))) return;
    const picked = await pickSavePath(withExtension(tab.record.name, format), folderOf(tab.record.path), format);
    if (!picked) return;
    const { path, asked } = targetPath(picked, format);
    done = busy(t('내보내는 중'));
    const paths = await exportPaths(tab, format, path);
    done();
    if (!(await mayWrite(tabs, paths, asked, null))) return;
    done = busy(t('내보내는 중'));
    await exportTab(tab, format, path, ready);
    notice(paths.length > 1 ? tx('그림 {n}장으로 내보냈습니다', { n: paths.length }) : t('내보냈습니다'));
  } catch (error) {
    // 암호를 묻다가 그만둔 것은 알릴 것이 없다.
    if (!(error instanceof SaveCancelled)) notice(t('내보내지 못했습니다'));
  } finally {
    done?.();
  }
}

/** 다른 이름으로 저장할 자리. `converted`가 있으면 계열을 건너 바꾼 바이트다(새 탭에 연다). */
export interface SaveAsTarget {
  path: string;
  converted?: Uint8Array;
}

/**
 * 다른 이름으로 저장의 앞 단계: 형식과 자리를 고른다. 취소면 null.
 * 고른 형식이 지금과 다르면 빠지는 것을 먼저 알린다.
 */
export async function pickSaveAs(tab: Tab, tabs: TabBar): Promise<SaveAsTarget | null> {
  const formats = saveAsFormats(tab.record.kind);
  if (formats.length === 0) {
    const path = await pickSavePath(tab.record.name, folderOf(tab.record.path));
    return path ? { path } : null;
  }
  const modern = modernOf(tab.record.kind);
  const format = await chooseDialog({
    title: t('저장할 형식'),
    message: modern
      ? tx('{old} 파일은 새 형식의 새 파일로 저장합니다. 원본은 그대로 남고, 매크로는 옮겨지지 않습니다.', { old: tab.record.kind.toUpperCase() })
      : undefined,
    options: options(formats),
    selected: modern ?? (tab.record.kind as ExportFormat),
    confirm: t('다음'),
  });
  if (!format) return null;
  const cross = isCross(tab.record.kind, format);
  if (cross && !(await confirmUnlocked(tab, format))) return null;
  const done = busy(t('저장하는 중'));
  let losses: Awaited<ReturnType<typeof conversionLosses>>;
  try {
    // 같은 계열의 암호 문서는 저장이 알아서 묻는다. 여기서는 빠지는 수만 센다.
    losses = await conversionLosses(tab, format, null);
  } finally {
    done();
  }
  if (!(await confirmLosses(losses.notes, format))) return null;
  const picked = await pickSavePath(withExtension(tab.record.name, format), folderOf(tab.record.path), format);
  if (!picked) return null;
  const { path, asked } = targetPath(picked, format);
  // 새 탭에 여는 저장은 지금 문서의 파일도 덮어쓰지 않는다.
  if (!(await mayWrite(tabs, [path], asked, cross ? null : tab))) return null;
  return cross ? { path, converted: losses.ready } : { path };
}
