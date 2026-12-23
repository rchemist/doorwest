// 읽기 모드의 HWP·HWPX 구조 뽑기: 엔진 API로 문단·표·그림을 문서 순서대로 읽어 읽기 모델(reader-model.ts)로 만든다.
// 문서를 바꾸지 않는다(읽는 호출만). 구역·문단을 한 줄로 세운 "순번(ord)"이 위치의 단위다: 읽기 화면의 블록마다 달려
// 쪽 보기와 자리를 주고받는다. 엔진이 못 읽는 문단·표는 건너뛰고 나머지는 계속 읽는다(절대 던지지 않는다).
import type { HwpDocument } from '@rhwp/core';
import { baseSize, cleanText, scaleFor } from './reader-model.ts';
import type { Align, Block, Cell } from './reader-model.ts';

// 글 조각을 못 읽는 모양(텍스트 상자·도형 안의 글)은 엔진 API가 문단 아래로만 열려 있어 아직 담지 않는다(품질 한계).
const MAX_CELL_TEXT = 2000;
const MAX_CELLS = 4000; // 이보다 큰 표는 앞 칸만(화면이 멎지 않게)

export type HwpSource = {
  /** 문단 개수(전 구역 합) */
  count: number;
  /** [from, to) 순번의 블록들. 빈 문단은 건너뛴다(블록이 없다). */
  extract(from: number, to: number): Block[];
  /** 순번의 문단이 놓인 쪽(0부터). 모르면 0. */
  pageOf(ord: number): number;
  /** 그 쪽에서 시작하는 첫 문단의 순번. 모르면 0. */
  ordOfPage(page: number): number;
  /** 만든 그림 주소를 거둔다. */
  dispose(): void;
};

type MakeUrl = (mime: string, data: Uint8Array) => string;

const json = <T>(s: string): T | null => { try { return JSON.parse(s) as T; } catch { return null; } };

function alignOf(a: unknown): Align {
  return a === 'center' ? 'center' : a === 'right' ? 'right' : 'left'; // 양쪽 맞춤은 좁은 폭에서 어색해 왼쪽으로
}

export function openHwpSource(doc: HwpDocument, makeUrl?: MakeUrl): HwpSource {
  // 구역별 문단 수 → 순번 ↔ (구역, 문단)
  const starts: number[] = [];
  let count = 0;
  let secs = 0;
  try { secs = doc.getSectionCount(); } catch { secs = 0; }
  for (let s = 0; s < secs; s++) {
    starts.push(count);
    try { count += doc.getParagraphCount(s); } catch { /* 구역을 못 읽으면 문단 0개로 */ }
  }
  const at = (ord: number): [number, number] => {
    let s = starts.length - 1;
    while (s > 0 && starts[s] > ord) s--;
    return [s, ord - starts[s]];
  };
  const urls: string[] = [];

  // 문단의 첫 글자 모양(크기 pt·굵기)과 정렬
  const look = (sec: number, para: number): { pt: number; bold: boolean; align: Align } => {
    const c = json<{ fontSize?: number; bold?: boolean }>(safe(() => doc.getCharPropertiesAt(sec, para, 0)));
    const p = json<{ alignment?: string }>(safe(() => doc.getParaPropertiesAt(sec, para)));
    return { pt: (c?.fontSize ?? 0) / 100, bold: c?.bold === true, align: alignOf(p?.alignment) };
  };
  const textOf = (sec: number, para: number): string => {
    const len = safe(() => doc.getParagraphLength(sec, para), 0);
    return len > 0 ? safe(() => doc.getTextRange(sec, para, 0, len), '') : '';
  };

  // 문서 기준 글자 크기: 앞쪽 글자 있는 문단 60개의 가운데 값
  const sizes: number[] = [];
  for (let o = 0; o < count && sizes.length < 60 && o < 600; o++) {
    const [s, p] = at(o);
    if (textOf(s, p).trim()) { const pt = look(s, p).pt; if (pt > 0) sizes.push(pt); }
  }
  const base = baseSize(sizes);

  function tableOf(sec: number, para: number, ci: number, ord: number): Block | null {
    const dims = json<{ rowCount?: number; colCount?: number; cellCount?: number }>(safe(() => doc.getTableDimensions(sec, para, ci)));
    const n = dims?.cellCount ?? 0;
    if (!dims || n <= 0) return null;
    const cells: Cell[] = [];
    for (let c = 0; c < Math.min(n, MAX_CELLS); c++) {
      const info = json<{ row?: number; col?: number; rowSpan?: number; colSpan?: number }>(safe(() => doc.getCellInfo(sec, para, ci, c)));
      if (!info) continue;
      let text = '';
      const ps = safe(() => doc.getCellParagraphCount(sec, para, ci, c), 0);
      for (let k = 0; k < ps && text.length < MAX_CELL_TEXT; k++) {
        const len = safe(() => doc.getCellParagraphLength(sec, para, ci, c, k), 0);
        const t = len > 0 ? safe(() => doc.getTextInCell(sec, para, ci, c, k, 0, Math.min(len, MAX_CELL_TEXT)), '') : '';
        if (t) text += (text ? '\n' : '') + t;
      }
      cells.push({ row: info.row ?? 0, col: info.col ?? 0, rowSpan: Math.max(1, info.rowSpan ?? 1), colSpan: Math.max(1, info.colSpan ?? 1), text });
    }
    return { kind: 'table', ord, rows: dims.rowCount ?? 0, cols: dims.colCount ?? 0, cells };
  }

  function imageOf(sec: number, para: number, ci: number, ord: number): Block | null {
    if (!makeUrl) return null;
    const mime = safe(() => doc.getControlImageMime(sec, para, '[]', ci), '');
    if (!mime) return null;
    const data = safe(() => doc.getControlImageData(sec, para, '[]', ci), null as Uint8Array | null);
    if (!data || !data.length) return null;
    const src = makeUrl(mime, data);
    urls.push(src);
    return { kind: 'image', ord, src };
  }

  return {
    count,
    extract(from, to) {
      const out: Block[] = [];
      for (let ord = Math.max(0, from); ord < Math.min(count, to); ord++) {
        const [sec, para] = at(ord);
        try {
          const text = cleanText(textOf(sec, para));
          if (text.trim()) {
            const l = look(sec, para);
            out.push({ kind: 'para', ord, text, scale: scaleFor(l.pt, base), bold: l.bold, align: l.align });
          }
          const pos = json<unknown[]>(safe(() => doc.getControlTextPositions(sec, para)));
          for (let ci = 0; ci < (Array.isArray(pos) ? pos.length : 0); ci++) {
            const b = tableOf(sec, para, ci, ord) ?? imageOf(sec, para, ci, ord);
            if (b) out.push(b);
          }
        } catch { /* 이 문단은 건너뛰고 계속 */ }
      }
      return out;
    },
    pageOf(ord) {
      const [s, p] = at(Math.max(0, Math.min(count - 1, ord)));
      return json<{ page?: number }>(safe(() => doc.getPageOfPosition(s, p)))?.page ?? 0;
    },
    ordOfPage(page) {
      // 쪽 번호는 문단 순서를 따라 커지므로, 그 쪽 이상이 되는 첫 순번을 이분 탐색한다.
      let lo = 0;
      let hi = count;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if (this.pageOf(mid) >= page) hi = mid; else lo = mid + 1;
      }
      return Math.min(lo, Math.max(0, count - 1));
    },
    dispose() {
      if (typeof URL !== 'undefined') for (const u of urls) { try { URL.revokeObjectURL(u); } catch { /* 이미 거둠 */ } }
      urls.length = 0;
    },
  };
}

function safe<T>(fn: () => T, fallback?: T): T {
  try { return fn(); } catch { return fallback as T; }
}
