// 쪽 배치 점검(MCP doc_check): 포크의 읽기 도구(`check_page_layout`·`check_heading_breaks`·`check_table_breaks`)
// 결과를 읽어 쪽 번호가 붙은 줄로 만든다. 좌표는 엔진의 쪽 배치 값에서 오므로 쪽 SVG 모양에 기대지 않는다.

export interface PageProblem {
  kind: 'past-bottom' | 'cell-clip' | 'blank-bottom' | 'blank-gap';
  /** 1부터. */
  page: number;
  message: string;
  /** 그 자리를 볼 때 doc_render에 줄 범위(쪽 높이의 %, 위아래 여유 5%). */
  from: number;
  to: number;
}

const PAGE_KINDS = new Set(['past-bottom', 'cell-clip', 'blank-bottom', 'blank-gap']);

/** check_page_layout 결과(`<document_content>` 안의 JSON)에서 쪽 번호와 doc_render 범위가 붙은 찾은 것들. */
export function pageProblems(content: string): PageProblem[] {
  const json = content.split('\n').find((line) => line.startsWith('{'));
  if (!json) return [];
  const items = (JSON.parse(json) as { findings?: Record<string, unknown>[] }).findings ?? [];
  return items.flatMap(({ kind, page, message, top, bottom, pageHeight }) => {
    if (typeof kind !== 'string' || !PAGE_KINDS.has(kind) || typeof page !== 'number') return [];
    const height = typeof pageHeight === 'number' && pageHeight > 0 ? pageHeight : 1;
    const percent = (y: unknown, fallback: number): number => (typeof y === 'number' ? (y / height) * 100 : fallback);
    return [{
      kind: kind as PageProblem['kind'],
      page,
      message: typeof message === 'string' ? message : '',
      from: Math.max(0, Math.floor(percent(top, 0)) - 5),
      to: Math.min(100, Math.ceil(percent(bottom, 100)) + 5),
    }];
  });
}

export interface HeadingBreak {
  /** 1부터. */
  page: number;
  message: string;
  where: string;
}

/** check_heading_breaks 결과(`<document_content>` 안의 JSON)에서 쪽 번호가 붙은 찾은 것들. */
export function headingBreaks(content: string): HeadingBreak[] {
  const json = content.split('\n').find((line) => line.startsWith('{'));
  if (!json) return [];
  const items = (JSON.parse(json) as { findings?: Record<string, unknown>[] }).findings ?? [];
  return items.flatMap(({ kind, page, message, section, paragraph }) => {
    if (kind !== 'heading-alone' || typeof page !== 'number') return [];
    return [{
      page,
      message: typeof message === 'string' ? message : '',
      where: `section ${typeof section === 'number' ? section : 0}, paragraph ${typeof paragraph === 'number' ? paragraph : 0}`,
    }];
  });
}

export interface TableBreak {
  kind: 'header-alone' | 'row-split';
  /** 1부터. */
  page: number;
  message: string;
  table: string;
}

/** check_table_breaks 결과(`<document_content>` 안의 JSON)에서 쪽 번호가 붙은 찾은 것들. */
export function tableBreaks(content: string): TableBreak[] {
  const json = content.split('\n').find((line) => line.startsWith('{'));
  if (!json) return [];
  const items = (JSON.parse(json) as { findings?: Record<string, unknown>[] }).findings ?? [];
  return items.flatMap((item) => {
    const { kind, page, message, table } = item;
    if ((kind !== 'header-alone' && kind !== 'row-split') || typeof page !== 'number') return [];
    const at = table as { section?: number; paragraph?: number; control?: number } | undefined;
    const where = at ? `section ${at.section ?? 0}, paragraph ${at.paragraph ?? 0}, control ${at.control ?? 0}` : 'unknown';
    return [{ kind, page, message: typeof message === 'string' ? message : '', table: where }];
  });
}
