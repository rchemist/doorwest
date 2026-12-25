// HWP 문서를 다른 형식의 바이트로. 엔진(@rhwp/core) 문서 하나를 받아 하는 순수한 일이라
// node 시험에서 그대로 부른다. 엔진을 올리는 일은 rhwp-core.ts가 한다.

/** 이 모듈이 쓰는 HwpDocument의 일부. */
export interface HwpSource {
  exportHwpWithReport(): { contentLoss(): string; takeBytes(): Uint8Array };
  exportHwpxWithReport(): { contentLoss(): string; takeBytes(): Uint8Array };
  getSectionCount(): number;
  getParagraphCount(section: number): number;
  getParagraphLength(section: number, paragraph: number): number;
  getControlTextPositions(section: number, paragraph: number): string;
  exportSelectionHtml(section: number, start: number, startOffset: number, end: number, endOffset: number): string;
  exportControlHtml(section: number, paragraph: number, cellPath: string, control: number): string;
}

export interface Converted {
  bytes: Uint8Array;
  /** 대상 형식에 담지 못한 요소 수. */
  lost: number;
}

/** HWP↔HWPX. */
export function toHwpFormat(doc: HwpSource, format: 'hwp' | 'hwpx'): Converted {
  const artifact = format === 'hwp' ? doc.exportHwpWithReport() : doc.exportHwpxWithReport();
  const report = JSON.parse(artifact.contentLoss()) as { count?: number };
  return { bytes: artifact.takeBytes(), lost: report.count ?? 0 };
}

const fragment = (html: string): string =>
  /<!--StartFragment-->\n?([\s\S]*?)<!--EndFragment-->/.exec(html)?.[1] ?? '';

/** 본문 문단 차례대로의 HTML 조각(글·표·그림). */
function bodyHtml(doc: HwpSource): string {
  let out = '';
  for (let section = 0; section < doc.getSectionCount(); section += 1) {
    for (let paragraph = 0; paragraph < doc.getParagraphCount(section); paragraph += 1) {
      const length = doc.getParagraphLength(section, paragraph);
      if (length > 0) out += fragment(doc.exportSelectionHtml(section, paragraph, 0, paragraph, length));
      const controls = (JSON.parse(doc.getControlTextPositions(section, paragraph)) as number[]).length;
      for (let control = 0; control < controls; control += 1) {
        // 표·그림이 아닌 컨트롤(구역·단 정의 등)은 주석만 오거나 오류다.
        try {
          out += fragment(doc.exportControlHtml(section, paragraph, '[]', control)).replace(/<!--[\s\S]*?-->\n?/g, '');
        } catch {
          continue;
        }
      }
    }
  }
  return out;
}

const escapeHtml = (s: string): string => s.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');

export function toHtml(doc: HwpSource, title: string): string {
  return `<!DOCTYPE html>\n<html>\n<head>\n<meta charset="utf-8">\n<title>${escapeHtml(title)}</title>\n</head>\n<body>\n${bodyHtml(doc)}</body>\n</html>\n`;
}

const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", '#39': "'", nbsp: ' ' };

/**
 * 위에서 만든 조각을 글로. 문단은 한 줄, 표의 행은 한 줄이며 칸은 탭으로 나눈다
 * (칸 안의 여러 문단·중첩 표는 빈칸으로 잇는다).
 */
export function htmlToText(html: string): string {
  let depth = 0;
  let cellStart = true;
  let out = '';
  for (const [token, tag] of html.matchAll(/<\/?([a-zA-Z0-9]+)[^>]*>|[^<]+/g)) {
    if (tag === undefined) {
      // 태그 사이의 줄바꿈은 조판용이다.
      const text = token.replace(/\n/g, '').replace(/&(#?\w+);/g, (all, name) => ENTITIES[name] ?? all);
      if (text === '') continue;
      out += text;
      cellStart = false;
      continue;
    }
    const closing = token.startsWith('</');
    const name = tag.toLowerCase();
    if (name === 'table') depth += closing ? -1 : 1;
    else if (name === 'td' && depth === 1 && !closing) {
      if (!/(^|\n)$/.test(out)) out += '\t';
      cellStart = true;
    } else if (name === 'tr' && depth === 1 && closing) out += '\n';
    else if (name === 'p') {
      if (depth === 0 && closing) out += '\n';
      else if (depth > 0 && !closing && !cellStart) out += ' ';
    }
  }
  return out;
}

export const toText = (doc: HwpSource): string => htmlToText(bodyHtml(doc));
