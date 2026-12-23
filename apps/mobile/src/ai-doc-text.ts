// AI에게 보낼 문서 글(요약·AI에게 넘기기): 읽기 화면과 같은 구조 소스(문단·표)에서 뽑아 띄어쓰기·줄바꿈을 살린다.
// 쪽 SVG 글자를 이어 붙이면(send-check.hwpPageText) 띄어쓰기·줄바꿈이 빠져 AI가 문장을 잘못 읽는다.
import { cleanText } from './reader-model.ts';
import type { Block, ReadSource } from './reader-model.ts';

/** 블록 → 글. 문단은 한 줄씩, 표는 행마다 칸을 " | "로 잇는다. 그림은 건너뛴다. */
export function blocksToText(blocks: Block[]): string {
  const out: string[] = [];
  for (const b of blocks) {
    if (b.kind === 'para') {
      const s = cleanText(b.text).replace(/[ \t]+$/gm, '');
      if (s.trim()) out.push(s);
    } else if (b.kind === 'table') {
      const rows = new Map<number, { col: number; text: string }[]>();
      for (const c of b.cells) {
        const s = cleanText(c.text).replace(/\s+/g, ' ').trim();
        if (!rows.has(c.row)) rows.set(c.row, []);
        rows.get(c.row)!.push({ col: c.col, text: s });
      }
      for (const r of [...rows.keys()].sort((x, y) => x - y)) {
        const line = rows.get(r)!.sort((x, y) => x.col - y.col).map((c) => c.text).filter(Boolean).join(' | ');
        if (line) out.push(line);
      }
    }
  }
  return out.join('\n');
}

/** 소스 전체를 덩어리씩 읽어 글로. limit 글자를 넘으면 멈춘다(뒤는 어차피 잘려 보내지 않는다). */
export async function sourceText(src: ReadSource, limit: number, yieldNow: () => Promise<void>): Promise<string> {
  const step = src.chunk ?? 16;
  const parts: string[] = [];
  let len = 0;
  for (let from = 0; from < src.count && len <= limit; from += step) {
    const s = blocksToText(await src.extract(from, Math.min(src.count, from + step)));
    if (s) { parts.push(s); len += s.length + 1; }
    await yieldNow();
  }
  return parts.join('\n');
}
