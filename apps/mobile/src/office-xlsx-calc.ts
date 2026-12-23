// XLSX 수식 다시 계산. 칸을 고치면 그 칸에 기대는 수식 칸(다른 시트·공유 수식 포함)만 찾아 다시 계산하고,
// 시트 XML의 캐시 값(<v>, t)을 새 값으로 쓴다. 다시 계산하지 않는 보기 프로그램도 맞는 값을 보여 주게 한다.
// 계산은 fast-formula-parser(MIT)로 한다. 엔진은 처음 고칠 때만 불러온다(이 파일 자체는 가볍다).
// 엔진이 못 푸는 수식(없는 함수·순환·바깥 파일 참조 등)은 틀린 숫자를 두지 않도록 캐시 값을 지운다.
// 바뀐 칸이 있는 시트 XML만 다시 쓴다. 나머지 파트는 바이트 그대로다.
import type { Package } from './office-ooxml';
import { REL_NS, S_NS, child, children, resolvePath } from './office-ooxml';

/** 칸 값. 오류는 { error: '#DIV/0!' } 꼴. */
export type CalcValue = number | string | boolean | { error: string } | null;

/** 다시 계산한 칸 하나. value가 undefined면 값을 알 수 없어 캐시를 지웠다. */
export type CalcResult = { sheet: string; r: number; c: number; value: CalcValue | undefined };

export type Calc = {
  /** 고친 칸의 새 값을 알린다(수식이었으면 이제 값이다). */
  setValue(sheet: string, r: number, c: number, el: Element | null, v: CalcValue): void;
  /** 시트 XML이 크게 바뀌었을 때(공유 수식 정리 등) 그 시트를 다시 읽는다. */
  reload(sheet: string): void;
  /** 고친 칸들에 기대는 수식을 다시 계산해 XML에 쓴다. 바뀐 칸 목록을 돌려준다. */
  recalc(edited: { sheet: string; r: number; c: number }[]): CalcResult[];
};

const MAX_C = 16384;
const key = (r: number, c: number) => r * MAX_C + c;

// ── 칸 주소 ──
function colNum(s: string): number {
  let n = 0;
  for (const ch of s) n = n * 26 + ch.charCodeAt(0) - 64;
  return n - 1;
}
function colName(c: number): string {
  let s = '';
  for (c += 1; c > 0; c = Math.floor((c - 1) / 26)) s = String.fromCharCode(65 + ((c - 1) % 26)) + s;
  return s;
}
function decodeRef(ref: string): [number, number] | null {
  const m = /^\$?([A-Z]{1,3})\$?(\d+)$/.exec(ref);
  return m ? [Number(m[2]) - 1, colNum(m[1])] : null;
}

// 수식 안의 칸 주소를 찾는 식. 글자열·따옴표 시트 이름·표 이름 괄호는 건너뛴다.
const TOKEN = /"(?:[^"]|"")*"|'(?:[^']|'')*'|\[(?:[^[\]]|\[[^\]]*\])*\]|(?<![A-Za-z0-9_.])(\$?)([A-Z]{1,3})(\$?)(\d+)(?![A-Za-z0-9_(.!])|(?<![A-Za-z0-9_.$])(\$?)([A-Z]{1,3}):(\$?)([A-Z]{1,3})(?![A-Za-z0-9_(.!])|(?<![A-Za-z0-9_.$])(\$?)(\d+):(\$?)(\d+)(?![A-Za-z0-9_(.!])/g;

/** 공유 수식: 기준 칸의 수식을 (dr, dc)만큼 옮긴 칸의 수식으로 바꾼다($ 붙은 쪽은 그대로). */
export function shiftFormula(f: string, dr: number, dc: number): string {
  if (!dr && !dc) return f;
  const row = (abs: string, n: string) => (abs ? abs + n : String(Number(n) + dr));
  const col = (abs: string, s: string) => (abs ? abs + s : colName(colNum(s) + dc));
  return f.replace(TOKEN, (m, a1, c1, a2, r1, b1, cA, b2, cB, d1, rA, d2, rB) => {
    if (c1 !== undefined) {
      const nr = a2 ? Number(r1) : Number(r1) + dr;
      const nc = a1 ? colNum(c1) : colNum(c1) + dc;
      if (nr < 1 || nc < 0 || nc >= MAX_C) return '#REF!';
      return `${a1 ? '$' : ''}${colName(nc)}${a2 ? '$' : ''}${nr}`;
    }
    if (cA !== undefined) return `${col(b1, cA)}:${col(b2, cB)}`;
    if (rA !== undefined) return `${row(d1, rA)}:${row(d2, rB)}`;
    return m;
  });
}

// ── 모델 ──
type Cell = {
  el: Element;
  v: CalcValue;
  /** 수식(공유 수식은 이 칸 기준으로 옮긴 것). 없으면 값 칸. */
  f?: string;
  /** 엔진으로 풀 수 없는 수식(여러 칸 배열 수식 등). 다시 계산할 차례면 값을 지운다. */
  opaque?: boolean;
};
type SheetModel = { name: string; path: string; cells: Map<number, Cell>; maxR: number; maxC: number };

function textOf(el: Element | null): string {
  if (!el) return '';
  // 윗주(rPh)는 빼고 <t>만 잇는다.
  let s = '';
  for (const t of Array.from(el.getElementsByTagNameNS(S_NS, 't'))) {
    if (t.parentElement?.localName !== 'rPh') s += t.textContent ?? '';
  }
  return s;
}

function cellValue(el: Element, sst: string[]): CalcValue {
  const t = el.getAttribute('t') ?? 'n';
  if (t === 'inlineStr') return textOf(child(el, S_NS, 'is'));
  const v = child(el, S_NS, 'v')?.textContent;
  if (v == null) return null;
  switch (t) {
    case 's': return sst[Number(v)] ?? '';
    case 'str': case 'd': return v;
    case 'b': return v === '1' || v === 'true';
    case 'e': return { error: v };
    default: { const n = Number(v); return Number.isFinite(n) ? n : v; }
  }
}

export async function createCalc(pkg: Package, wbPath: string, paths: Map<string, string>): Promise<Calc | null> {
  // 수식이 하나도 없으면 엔진을 부르지 않는다.
  const anyFormula = [...paths.values()].some((p) => (pkg.part(p)?.doc.getElementsByTagNameNS(S_NS, 'f').length ?? 0) > 0);
  if (!anyFormula) return null;
  const { default: FormulaParser } = await import('fast-formula-parser');
  const { FormulaError, FormulaHelpers: H, Types, DepParser } = FormulaParser;

  // 공유 글자표.
  const sst: string[] = [];
  const relPath = wbPath.replace(/[^/]+$/, (f) => `_rels/${f}.rels`);
  for (const r of Array.from(pkg.part(relPath)?.doc.getElementsByTagNameNS(REL_NS, 'Relationship') ?? [])) {
    if (!(r.getAttribute('Type') ?? '').endsWith('/sharedStrings')) continue;
    const doc = pkg.part(resolvePath(wbPath, r.getAttribute('Target') ?? ''))?.doc;
    for (const si of children(doc?.documentElement ?? ({} as Element), S_NS, 'si')) sst.push(textOf(si));
  }

  // 시트 이름은 대소문자를 가리지 않는다.
  const sheets: SheetModel[] = [...paths].map(([name, path]) => ({ name, path, cells: new Map(), maxR: -1, maxC: -1 }));
  const byName = new Map(sheets.map((s) => [s.name.toUpperCase(), s]));
  const sheetOf = (name: string | undefined) => (name == null ? undefined : byName.get(name.toUpperCase()));

  // 정의된 이름(한 칸·한 범위만). 시트 전용 이름이 먼저다.
  const names = new Map<string, string>();
  const sheetOrder = Array.from(pkg.part(wbPath)?.doc.getElementsByTagNameNS(S_NS, 'sheet') ?? []).map((e) => e.getAttribute('name') ?? '');
  for (const d of Array.from(pkg.part(wbPath)?.doc.getElementsByTagNameNS(S_NS, 'definedName') ?? [])) {
    const local = d.getAttribute('localSheetId');
    const scope = local != null ? (sheetOrder[Number(local)] ?? '').toUpperCase() : '';
    names.set(`${scope}\u0000${(d.getAttribute('name') ?? '').toUpperCase()}`, d.textContent ?? '');
  }
  let unresolved = false; // 이름 풀기 실패 표시(DepParser·계산 둘 다)
  function onVariable(name: string, sheet: string) {
    const text = names.get(`${sheet.toUpperCase()}\u0000${name.toUpperCase()}`) ?? names.get(`\u0000${name.toUpperCase()}`);
    const m = text && /^(?:'((?:[^']|'')+)'|([^!'"\s]+))!\$?([A-Z]{1,3})\$?(\d+)(?::\$?([A-Z]{1,3})\$?(\d+))?$/.exec(text.trim());
    const s = m && sheetOf((m[1] ?? m[2]).replace(/''/g, "'"));
    if (!m || !s) { unresolved = true; return null; }
    const from = { row: Number(m[4]), col: colNum(m[3]) + 1 };
    return m[5] ? { sheet: s.name, from, to: { row: Number(m[6]), col: colNum(m[5]) + 1 } } : { sheet: s.name, ...from };
  }

  function load(s: SheetModel) {
    s.cells.clear();
    s.maxR = s.maxC = -1;
    const doc = pkg.part(s.path)?.doc;
    const data = doc?.getElementsByTagNameNS(S_NS, 'sheetData')[0];
    if (!data) return;
    const masters = new Map<string, { f: string; r: number; c: number }>();
    const sharedKids: [Cell, string, number, number][] = [];
    const arrays: { r1: number; c1: number; r2: number; c2: number; f: string }[] = [];
    let r = -1;
    for (const row of children(data, S_NS, 'row')) {
      r = row.hasAttribute('r') ? Number(row.getAttribute('r')) - 1 : r + 1;
      let c = -1;
      for (const el of children(row, S_NS, 'c')) {
        const ref = el.getAttribute('r');
        c = ref ? decodeRef(ref)?.[1] ?? c + 1 : c + 1;
        const cell: Cell = { el, v: cellValue(el, sst) };
        const f = child(el, S_NS, 'f');
        if (f) {
          const ft = f.getAttribute('t');
          const text = f.textContent ?? '';
          if (ft === 'shared') {
            const si = f.getAttribute('si') ?? '';
            if (text) { masters.set(si, { f: text, r, c }); cell.f = text; } else sharedKids.push([cell, si, r, c]);
          } else if (ft === 'array') {
            cell.f = text;
            const g = /^([A-Z]+\d+)(?::([A-Z]+\d+))?$/.exec(f.getAttribute('ref') ?? '');
            const a = g && decodeRef(g[1]);
            const b = g && decodeRef(g[2] ?? g[1]);
            if (a && b && (a[0] !== b[0] || a[1] !== b[1])) { cell.opaque = true; arrays.push({ r1: a[0], c1: a[1], r2: b[0], c2: b[1], f: text }); }
          } else if (ft !== 'dataTable' && text) cell.f = text;
          // dataTable(가상 분석 표)은 다시 계산하지 않는다.
        }
        s.cells.set(key(r, c), cell);
        if (r > s.maxR) s.maxR = r;
        if (c > s.maxC) s.maxC = c;
      }
    }
    for (const [cell, si, r2, c2] of sharedKids) {
      const m = masters.get(si);
      if (m) cell.f = shiftFormula(m.f, r2 - m.r, c2 - m.c);
    }
    // 여러 칸 배열 수식의 나머지 칸: 같은 수식에 기대는 풀 수 없는 칸으로 둔다.
    for (const a of arrays) {
      for (let rr = a.r1; rr <= a.r2; rr++) for (let cc = a.c1; cc <= a.c2; cc++) {
        const cell = s.cells.get(key(rr, cc));
        if (cell && !cell.f) { cell.f = a.f; cell.opaque = true; }
      }
    }
  }
  for (const s of sheets) load(s);

  // ── 의존 관계(수식 → 기대는 칸·범위). 수식이 바뀌면 다시 짓는다. ──
  type Id = string; // "시트번호:key"
  const idOf = (si: number, k: number): Id => `${si}:${k}`;
  let single: Map<Id, Id[]> | null = null;
  let ranges: { si: number; r1: number; c1: number; r2: number; c2: number; dep: Id }[] = [];
  let always: Id[] = []; // 의존을 알 수 없는 수식: 고칠 때마다 다시 계산(대개 값을 지운다)
  type Area = { si: number; r1: number; c1: number; r2: number; c2: number };
  let fwd = new Map<Id, Area[]>(); // 수식이 기대는 칸·범위(계산 순서용)
  const dep = new DepParser({ onVariable });

  function buildDeps() {
    const map = new Map<Id, Id[]>();
    single = map;
    ranges = [];
    always = [];
    fwd = new Map();
    sheets.forEach((s, si) => {
      for (const [k, cell] of s.cells) {
        if (!cell.f) continue;
        const id = idOf(si, k);
        let refs: ReturnType<typeof dep.parse>;
        unresolved = false;
        try {
          refs = dep.parse(cell.f, { sheet: s.name, row: Math.floor(k / MAX_C) + 1, col: (k % MAX_C) + 1 });
        } catch { always.push(id); continue; }
        if (unresolved) { always.push(id); continue; }
        const areas: Area[] = [];
        fwd.set(id, areas);
        for (const ref of refs) {
          const t = sheets.indexOf(sheetOf(ref.sheet) as SheetModel);
          if (t < 0) { always.push(id); break; }
          if ('from' in ref) {
            const g = { si: t, r1: ref.from.row - 1, c1: ref.from.col - 1, r2: ref.to.row - 1, c2: ref.to.col - 1 };
            ranges.push({ ...g, dep: id });
            areas.push(g);
          } else {
            areas.push({ si: t, r1: ref.row - 1, c1: ref.col - 1, r2: ref.row - 1, c2: ref.col - 1 });
            const rid = idOf(t, key(ref.row - 1, ref.col - 1));
            const list = map.get(rid);
            if (list) list.push(id); else map.set(rid, [id]);
          }
        }
      }
    });
  }

  // ── 계산 ──
  const UNKNOWN = Symbol('unknown');
  const ERRORS = new Set(['#DIV/0!', '#N/A', '#NAME?', '#NULL!', '#NUM!', '#REF!', '#VALUE!']);
  const toEngine = (v: CalcValue) => (v != null && typeof v === 'object' ? new FormulaError(v.error) : v);

  // 엔진에 비어 있는 함수를 채운다.
  const nums = (params: Parameters<typeof H.flattenParams>[0]) => {
    const out: number[] = [];
    H.flattenParams(params, Types.NUMBER, true, (item, info) => {
      if (item instanceof FormulaError) throw item;
      if (typeof item === 'number' && (info.isLiteral || Number.isFinite(item))) out.push(item);
    });
    return out;
  };
  const functions = {
    MAX: (...p: Parameters<typeof nums>[0]) => { const n = nums(p); return n.length ? Math.max(...n) : 0; },
    MIN: (...p: Parameters<typeof nums>[0]) => { const n = nums(p); return n.length ? Math.min(...n) : 0; },
    MEDIAN: (...p: Parameters<typeof nums>[0]) => {
      const n = nums(p).sort((a, b) => a - b);
      if (!n.length) throw FormulaError.NUM;
      const h = n.length >> 1;
      return n.length % 2 ? n[h] : (n[h - 1] + n[h]) / 2;
    },
    COUNTA: (...p: Parameters<typeof nums>[0]) => {
      let k = 0;
      H.flattenParams(p, null, true, (item) => { if (item != null && item !== '') k++; });
      return k;
    },
    LEN: (t: Parameters<typeof nums>[0][0]) => String(H.accept(t, Types.STRING)).length,
  };

  let memo = new Map<Id, CalcValue | typeof UNKNOWN>();
  let busy = new Set<Id>();
  let dirty = new Set<Id>();

  function valueAt(si: number, r: number, c: number): unknown {
    const id = idOf(si, key(r, c));
    const cell = sheets[si].cells.get(key(r, c));
    if (!cell) return null;
    // 캐시 값이 없는 수식 칸은 이번에 함께 계산한다.
    if (!dirty.has(id) && !(cell.f && !child(cell.el, S_NS, 'v'))) return toEngine(cell.v);
    const v = evaluate(si, key(r, c));
    if (v === UNKNOWN) throw new Error('unknown');
    return toEngine(v);
  }

  // 엔진의 파서는 다시 들어갈 수 없다(계산 중 다른 칸을 계산하면 상태가 섞인다). 깊이마다 하나씩 쓴다.
  const parsers: InstanceType<typeof FormulaParser>[] = [];
  let depth = 0;
  const config: ConstructorParameters<typeof FormulaParser>[0] = {
    functions,
    onVariable,
    onCell: ({ sheet, row, col }) => {
      const s = sheetOf(sheet);
      if (!s) throw new Error('sheet');
      return valueAt(sheets.indexOf(s), row - 1, col - 1);
    },
    onRange: ({ sheet, from, to }) => {
      const s = sheetOf(sheet);
      if (!s) throw new Error('sheet');
      const si = sheets.indexOf(s);
      // 열 전체(A:A)·행 전체는 쓰인 범위까지만 본다.
      const r2 = Math.min(to.row - 1, s.maxR);
      const c2 = Math.min(to.col - 1, s.maxC);
      const out: unknown[][] = [];
      for (let r = from.row - 1; r <= r2; r++) {
        const line: unknown[] = [];
        for (let c = from.col - 1; c <= c2; c++) line.push(valueAt(si, r, c));
        out.push(line);
      }
      return out.length ? out : [[null]];
    },
  };

  function evaluate(si: number, k: number): CalcValue | typeof UNKNOWN {
    const id = idOf(si, k);
    if (memo.has(id)) return memo.get(id)!;
    const s = sheets[si];
    const cell = s.cells.get(k)!;
    // 순환·풀 수 없는 수식·너무 깊은 사슬
    if (busy.has(id) || !cell.f || cell.opaque || depth >= 32) { memo.set(id, UNKNOWN); return UNKNOWN; }
    busy.add(id);
    const parser = (parsers[depth] ??= new FormulaParser(config));
    depth++;
    let out: CalcValue | typeof UNKNOWN = UNKNOWN;
    try {
      unresolved = false;
      let res = parser.parse(cell.f, { sheet: s.name, row: Math.floor(k / MAX_C) + 1, col: (k % MAX_C) + 1 }, true);
      // 한 칸 결과만 쓴다(배열이면 왼쪽 위).
      while (Array.isArray(res)) res = res[0];
      if (unresolved) out = UNKNOWN;
      else if (res instanceof FormulaError) out = ERRORS.has(res.error) && !res.message ? { error: res.error } : UNKNOWN;
      else if (res == null) out = 0;
      else if (typeof res === 'number') out = Number.isFinite(res) ? res : { error: '#NUM!' };
      else if (typeof res === 'string' || typeof res === 'boolean') out = res;
    } catch {
      out = UNKNOWN;
    }
    depth--;
    busy.delete(id);
    memo.set(id, out);
    return out;
  }

  // 캐시 값을 XML에 쓴다. <v>는 <f> 바로 뒤에 둔다.
  function writeV(path: string, el: Element, v: CalcValue | undefined) {
    const doc = el.ownerDocument;
    for (const e of children(el, S_NS, 'v')) e.remove();
    el.removeAttribute('t');
    if (v !== undefined && v !== null) {
      let text: string;
      if (typeof v === 'number') text = String(v);
      else if (typeof v === 'boolean') { el.setAttribute('t', 'b'); text = v ? '1' : '0'; }
      else if (typeof v === 'string') { el.setAttribute('t', 'str'); text = v; }
      else { el.setAttribute('t', 'e'); text = v.error; }
      const pre = doc.documentElement.prefix;
      const ve = doc.createElementNS(S_NS, pre ? `${pre}:v` : 'v');
      ve.textContent = text;
      const f = child(el, S_NS, 'f');
      el.insertBefore(ve, f ? f.nextSibling : el.firstChild);
    }
    pkg.touch(path);
  }

  // 다시 계산할 칸을 기대는 쪽이 먼저 오도록 늘어놓는다(깊이 우선, 스택으로).
  function order(): Id[] {
    const list: Id[] = [];
    const seen = new Set<Id>();
    const dirtyAt = (g: Area): Id[] => {
      const s = sheets[g.si];
      const r2 = Math.min(g.r2, s.maxR), c2 = Math.min(g.c2, s.maxC);
      const area = (r2 - g.r1 + 1) * (c2 - g.c1 + 1);
      const hits: Id[] = [];
      if (area <= 0) return hits;
      if (area <= dirty.size) {
        for (let r = g.r1; r <= r2; r++) for (let c = g.c1; c <= c2; c++) { const id = idOf(g.si, key(r, c)); if (dirty.has(id)) hits.push(id); }
      } else {
        for (const id of dirty) {
          const [si, k] = id.split(':').map(Number);
          const r = Math.floor(k / MAX_C), c = k % MAX_C;
          if (si === g.si && r >= g.r1 && r <= r2 && c >= g.c1 && c <= c2) hits.push(id);
        }
      }
      return hits;
    };
    for (const start of dirty) {
      if (seen.has(start)) continue;
      seen.add(start);
      const stack: [Id, Id[]][] = [[start, (fwd.get(start) ?? []).flatMap(dirtyAt)]];
      while (stack.length) {
        const top = stack[stack.length - 1];
        const next = top[1].pop();
        if (next === undefined) { list.push(top[0]); stack.pop(); continue; }
        if (seen.has(next)) continue;
        seen.add(next);
        stack.push([next, (fwd.get(next) ?? []).flatMap(dirtyAt)]);
      }
    }
    return list;
  }

  const same = (a: CalcValue | undefined, b: CalcValue | undefined) =>
    a === b || (a != null && b != null && typeof a === 'object' && typeof b === 'object' && a.error === b.error);

  return {
    setValue(sheet, r, c, el, v) {
      const s = sheetOf(sheet);
      if (!s) return;
      const k = key(r, c);
      if (s.cells.get(k)?.f) single = null; // 수식이 값으로 바뀌었다
      if (el) s.cells.set(k, { el, v });
      else s.cells.delete(k);
      if (r > s.maxR) s.maxR = r;
      if (c > s.maxC) s.maxC = c;
    },
    reload(sheet) {
      const s = sheetOf(sheet);
      if (s) { load(s); single = null; }
    },
    recalc(edited) {
      if (!single) buildDeps();
      // 고친 칸에서 시작해 기대는 수식을 넓혀 간다.
      dirty = new Set(always);
      const queue: [number, number][] = [];
      for (const e of edited) {
        const s = sheetOf(e.sheet);
        if (s) queue.push([sheets.indexOf(s), key(e.r, e.c)]);
      }
      for (const id of always) { const [a, b] = id.split(':').map(Number); queue.push([a, b]); }
      while (queue.length) {
        const [si, k] = queue.pop()!;
        const r = Math.floor(k / MAX_C), c = k % MAX_C;
        const hits = [...(single!.get(idOf(si, k)) ?? [])];
        for (const g of ranges) if (g.si === si && r >= g.r1 && r <= g.r2 && c >= g.c1 && c <= g.c2) hits.push(g.dep);
        for (const id of hits) {
          if (dirty.has(id)) continue;
          dirty.add(id);
          const [a, b] = id.split(':').map(Number);
          queue.push([a, b]);
        }
      }
      memo = new Map();
      busy = new Set();
      depth = 0;
      const out: CalcResult[] = [];
      for (const id of order()) {
        const [si, k] = id.split(':').map(Number);
        const s = sheets[si];
        const cell = s.cells.get(k);
        if (!cell?.f) continue;
        const res = evaluate(si, k);
        const v = res === UNKNOWN ? undefined : res;
        const had = child(cell.el, S_NS, 'v') != null;
        if (same(v, cell.v) && (v !== undefined || !had)) continue;
        if (v === undefined && !had) continue;
        writeV(s.path, cell.el, v);
        cell.v = v ?? null;
        out.push({ sheet: s.name, r: Math.floor(k / MAX_C), c: k % MAX_C, value: v });
      }
      dirty = new Set();
      return out;
    },
  };
}
