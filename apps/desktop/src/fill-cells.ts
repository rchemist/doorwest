// 표 여러 칸을 차례로 채우고 결과 하나로 묶는다(mcp-bridge.ts의 `set_cells`).

export const MAX_CELLS = 400;

export interface Cell {
  row: number;
  column: number;
  text: string;
}

interface Reply {
  content: Array<{ type: string; text?: string }>;
  isError?: boolean;
  structuredContent?: Record<string, unknown>;
}

/** 쓰기로 쪽 수가 달라졌으면 에이전트에게 알리는 한 줄. */
export function pageNote(before: unknown, after: unknown): string {
  if (typeof before !== 'number' || typeof after !== 'number' || before === after) return '';
  return `\nThe document now has ${after} page${after === 1 ? '' : 's'} (${before} before this edit).`;
}

/** 한 칸이 안 되면 나머지는 계속하고, 안 된 칸과 까닭을 모아 알린다. 첫 칸부터 안 되면 표를 잘못 짚은 것이라 멈춘다. */
export async function fillCells<R extends Reply>(
  cells: Cell[],
  set: (cell: Cell, first: boolean) => Promise<R>,
): Promise<{ merged: R; done: R[] }> {
  const done: R[] = [];
  const failed: string[] = [];
  let before: unknown;
  let after: unknown;
  let pagesBefore: unknown;
  let pagesAfter: unknown;
  for (const { row, column, text } of cells) {
    const reply = await set({ row, column, text }, done.length === 0);
    const body = reply.structuredContent ?? {};
    if (reply.isError || body.applied !== true) {
      if (done.length === 0) return { merged: reply, done };
      failed.push(`row ${row}, column ${column}: ${String(body.content ?? reply.content[0]?.text ?? 'failed')}`);
      continue;
    }
    before ??= body.changeSeqBefore;
    after = body.changeSeqAfter;
    pagesBefore ??= body.pagesBefore;
    pagesAfter = body.pagesAfter;
    done.push(reply);
  }
  const seq = { applied: true, changeSeqBefore: before, changeSeqAfter: after };
  const content = `Set ${done.length} of ${cells.length} cells.${failed.length ? ` Not set:\n${failed.join('\n')}` : ''}${pageNote(pagesBefore, pagesAfter)}`;
  const merged = {
    content: [{ type: 'text', text: `${content}\n${JSON.stringify(seq)}` }],
    isError: false,
    structuredContent: { ok: failed.length === 0, ...seq, content },
  } as unknown as R;
  return { merged, done };
}
