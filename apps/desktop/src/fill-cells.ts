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

/**
 * 채우려는 칸에 이미 글이 있으면 그 자리를 적은 거절 글. 줄을 하나 잘못 세면 제목 칸을 덮고 나머지도
 * 한 줄씩 밀리므로, 하나라도 걸리면 아무 칸도 쓰지 않는다.
 */
export function occupiedRefusal(cells: Cell[], held: string[]): string | null {
  const taken = cells.flatMap(({ row, column, text }, at) => {
    const old = (held[at] ?? '').trim();
    return old && old !== text.trim() ? [`row ${row}, column ${column} holds "${old.slice(0, 60)}"`] : [];
  });
  if (taken.length === 0) return null;
  const more = taken.length > 12 ? ` and ${taken.length - 12} more` : '';
  return `Nothing was written: these cells already have text: ${taken.slice(0, 12).join('; ')}${more}. `
    + 'Rows and columns count from 1 and the heading row is row 1, so the first row to fill is usually row 2. '
    + 'Send the call again with the right rows, or with overwrite true if you mean to replace these texts.';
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
