// fast-formula-parser(MIT)는 타입을 싣지 않는다. 이 앱이 쓰는 부분만 적는다.
declare module 'fast-formula-parser' {
  export type CellRef = { sheet: string; row: number; col: number };
  export type RangeRef = { sheet: string; from: { row: number; col: number }; to: { row: number; col: number } };
  export type Position = { sheet: string; row: number; col: number };
  export type Param = { value: unknown; isArray?: boolean; isRangeRef?: boolean; isCellRef?: boolean; omitted?: boolean };

  export class FormulaError extends Error {
    constructor(error: string, msg?: string, details?: unknown);
    readonly error: string;
    static readonly NUM: FormulaError;
    details?: unknown;
  }

  export class DepParser {
    constructor(config?: { onVariable?: (name: string, sheet: string) => CellRef | RangeRef | null });
    parse(formula: string, position: Position, ignoreError?: boolean): (CellRef | RangeRef)[];
  }

  export default class FormulaParser {
    constructor(config?: {
      functions?: Record<string, (...args: Param[]) => unknown>;
      onCell?: (ref: CellRef) => unknown;
      onRange?: (ref: RangeRef) => unknown[][];
      onVariable?: (name: string, sheet: string) => CellRef | RangeRef | null;
    });
    parse(formula: string, position: Position, allowReturnArray?: boolean): unknown;
    static DepParser: typeof DepParser;
    static FormulaError: typeof FormulaError;
    static FormulaHelpers: {
      flattenParams(params: Param[], type: number | null, allowUnion: boolean, hook: (item: unknown, info: { isLiteral: boolean }) => void): void;
      accept(param: Param, type: number, defValue?: unknown): unknown;
    };
    static Types: { NUMBER: number; STRING: number; BOOLEAN: number };
  }
}
