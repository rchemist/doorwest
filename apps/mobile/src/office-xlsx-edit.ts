// XLSX 고치기: 칸 하나가 고칠 자리 하나다(사용 범위 안의 빈 칸도). 값은 xl/worksheets/sheetN.xml의
// <c>에 바로 쓴다. 숫자는 숫자(<v>)로, 글자는 t="inlineStr"(<is><t>)로 써서 sharedStrings.xml은 손대지 않는다.
// 저장할 때 xl/workbook.xml의 calcPr에 fullCalcOnLoad="1"을 넣어, 여는 프로그램이 수식을 다시 계산하게 한다.
// 수식 칸을 고치면 묻지 않고 값으로 바꾸고(한 번만 안내), 계산 순서표(calcChain.xml)를 걷어 낸다
// (없는 수식을 가리키면 Excel이 복구 창을 띄운다). 화면은 SheetJS 칸 값을 고치고 그 행만 다시 그린다.
// 고친 칸에 기대는 수식은 office-xlsx-calc.ts가 다시 계산해 캐시 값(<v>)과 화면을 함께 고친다
// (다시 계산하지 않는 보기 프로그램도 맞는 값을 보게).
import { SSF, utils } from 'xlsx';
import type { CellObject } from 'xlsx';
import type { OfficeEdit, OfficeSpot, OfficeUi } from './office-types';
import { t } from './i18n.ts';
import { CT_NS, Package, REL_NS, S_NS, XML_NS, child, children, findRe, resolvePath } from './office-ooxml';
import { HEAD_H, HEAD_W, cellAt, cellRect, cellText } from './office-xlsx';
import type { Sheet } from './office-xlsx';
import { createCalc, shiftFormula } from './office-xlsx-calc';
import type { Calc, CalcResult, CalcValue } from './office-xlsx-calc';

// 숫자로 쓸 글자: 0으로 시작하는 번호(010…·007)는 글자로 둔다. 천 단위 쉼표는 받는다.
const NUM = /^[-+]?(?:0|[1-9]\d*|[1-9]\d{0,2}(?:,\d{3})+)(?:\.\d+)?$|^[-+]?0?\.\d+$/;

// 시트 이름 → 시트 XML 경로(workbook.xml + workbook.xml.rels).
function sheetPaths(pkg: Package): { wbPath: string; paths: Map<string, string> } {
  let wbPath = 'xl/workbook.xml';
  const root = pkg.part('_rels/.rels');
  for (const r of Array.from(root?.doc.getElementsByTagNameNS(REL_NS, 'Relationship') ?? [])) {
    if ((r.getAttribute('Type') ?? '').endsWith('/officeDocument')) wbPath = resolvePath('', r.getAttribute('Target') ?? wbPath);
  }
  const relPath = wbPath.replace(/[^/]+$/, (f) => `_rels/${f}.rels`);
  const targets = new Map<string, string>();
  for (const r of Array.from(pkg.part(relPath)?.doc.getElementsByTagNameNS(REL_NS, 'Relationship') ?? [])) {
    targets.set(r.getAttribute('Id') ?? '', resolvePath(wbPath, r.getAttribute('Target') ?? ''));
  }
  const paths = new Map<string, string>();
  const wb = pkg.part(wbPath);
  for (const s of Array.from(wb?.doc.getElementsByTagNameNS(S_NS, 'sheet') ?? [])) {
    // r:id는 관계 이름공간 속성이다. 접두사가 달라도 지역 이름 id로 찾는다.
    const rid = Array.from(s.attributes).find((a) => a.localName === 'id')?.value ?? '';
    const t = targets.get(rid);
    if (t) paths.set(s.getAttribute('name') ?? '', t);
  }
  return { wbPath, paths };
}

// 칸 주소 "B12" → [행, 열](0부터).
function decodeRef(ref: string): [number, number] | null {
  const m = /^\$?([A-Z]+)\$?(\d+)$/.exec(ref);
  if (!m) return null;
  return [Number(m[2]) - 1, utils.decode_col(m[1])];
}

export function createXlsxEdit(
  bytes: Uint8Array,
  sheets: Sheet[],
  repaintRow: (s: Sheet, i: number) => void,
  ui: OfficeUi,
): OfficeEdit {
  const pkg = new Package(bytes);
  // 그린 행·열 번호에서 순번을 찾는다(정렬돼 있다).
  const idx = (arr: number[], v: number) => { const i = arr.indexOf(v); return i; };
  const { wbPath, paths } = sheetPaths(pkg);
  if (!sheets.every((s) => paths.has(s.name))) throw new Error(t("시트 경로를 찾지 못했어요"));
  let toldFormula = false;
  let dropChain = false; // 수식을 값으로 바꿨으면 저장 때 calcChain을 걷는다
  let changed = false;

  const qname = (doc: XMLDocument, local: string) => {
    const pre = doc.documentElement.prefix;
    return pre ? `${pre}:${local}` : local;
  };

  // 시트 XML의 <c>를 찾는다. create면 행·칸을 순서에 맞게 새로 만든다.
  function cellEl(path: string, r: number, c: number, create: boolean): Element | null {
    const part = pkg.part(path);
    if (!part) return null;
    const doc = part.doc;
    const data = doc.getElementsByTagNameNS(S_NS, 'sheetData')[0];
    if (!data) return null;
    let row: Element | null = null;
    let before: Element | null = null;
    let n = -1;
    for (const e of children(data, S_NS, 'row')) {
      n = e.hasAttribute('r') ? Number(e.getAttribute('r')) - 1 : n + 1;
      if (n === r) { row = e; break; }
      if (n > r) { before = e; break; }
    }
    if (!row) {
      if (!create) return null;
      row = doc.createElementNS(S_NS, qname(doc, 'row'));
      row.setAttribute('r', String(r + 1));
      data.insertBefore(row, before);
    }
    let k = -1;
    let after: Element | null = null;
    for (const e of children(row, S_NS, 'c')) {
      const ref = e.getAttribute('r');
      k = ref ? decodeRef(ref)?.[1] ?? k + 1 : k + 1;
      if (k === c) return e;
      if (k > c) { after = e; break; }
    }
    if (!create) return null;
    const cel = doc.createElementNS(S_NS, qname(doc, 'c'));
    cel.setAttribute('r', utils.encode_cell({ r, c }));
    // 열 기본 서식(<col style>)이 있으면 따른다.
    for (const col of Array.from(doc.getElementsByTagNameNS(S_NS, 'col'))) {
      const lo = Number(col.getAttribute('min')) - 1;
      const hi = Number(col.getAttribute('max')) - 1;
      if (c >= lo && c <= hi && col.getAttribute('style')) { cel.setAttribute('s', col.getAttribute('style')!); break; }
    }
    row.insertBefore(cel, after);
    row.removeAttribute('spans'); // 칸 범위 힌트가 틀리지 않게 지운다(없어도 된다).
    return cel;
  }

  // 공유 수식의 기준 칸을 값으로 바꾸면, 같은 si를 쓰는 다음 칸을 새 기준으로 올린다(기준 없는 공유 수식은 깨진 파일이다).
  // 새 기준의 수식은 원래 수식을 그 칸 자리로 옮긴 것이고, ref 범위는 그대로 둔다(범위 안에 공유 수식이 아닌 칸이 있어도 된다).
  function promoteShared(path: string, master: Element, f: Element) {
    const doc = pkg.part(path)!.doc;
    const si = f.getAttribute('si');
    const from = decodeRef(master.getAttribute('r') ?? '');
    const next = Array.from(doc.getElementsByTagNameNS(S_NS, 'f'))
      .find((e) => e !== f && e.getAttribute('t') === 'shared' && e.getAttribute('si') === si);
    const to = next && decodeRef(next.parentElement?.getAttribute('r') ?? '');
    if (!next || !from || !to) return;
    next.textContent = shiftFormula(f.textContent ?? '', to[0] - from[0], to[1] - from[1]);
    next.setAttribute('ref', f.getAttribute('ref')!);
  }

  // 수식 다시 계산: 엔진은 처음 고칠 때 불러온다. 고친 칸을 모았다가 차례로 계산한다.
  let calcLoad: Promise<Calc | null> | null = null;
  let calc: Calc | null = null;
  let pending: Promise<void> = Promise.resolve();
  const edited: { sheet: string; r: number; c: number }[] = [];

  function queueRecalc() {
    calcLoad ??= createCalc(pkg, wbPath, paths).catch(() => null).then((k) => (calc = k));
    pending = pending.then(async () => {
      const k = await calcLoad;
      const list = edited.splice(0);
      if (!k || !list.length) return;
      let out: CalcResult[] = [];
      try { out = k.recalc(list); } catch { return; }
      showResults(out);
    });
  }

  // 다시 계산한 값을 화면(SheetJS 칸)에 옮기고 그 행들을 다시 그린다.
  function showResults(out: CalcResult[]) {
    const touched = new Map<Sheet, Set<number>>();
    for (const res of out) {
      const s = sheets.find((x) => x.name === res.sheet);
      if (!s) continue; // 숨긴 시트
      const data = (s.ws['!data'] ??= []) as CellObject[][];
      const old = data[res.r]?.[res.c];
      const v = res.value;
      const cell = { ...(old ?? {}) } as CellObject;
      delete cell.w;
      if (v === undefined || v === null) { cell.t = 'z'; delete cell.v; }
      else if (typeof v === 'number') {
        cell.t = 'n'; cell.v = v;
        try { cell.w = SSF.format(cell.z ?? 'General', v); } catch { cell.w = String(v); }
      } else if (typeof v === 'boolean') { cell.t = 'b'; cell.v = v; cell.w = v ? 'TRUE' : 'FALSE'; }
      else if (typeof v === 'string') { cell.t = 's'; cell.v = v; cell.w = v; }
      else { cell.t = 'e'; cell.v = 0; cell.w = v.error; }
      (data[res.r] ??= [])[res.c] = cell;
      const i = idx(s.rows, res.r);
      if (i >= 0) { const set = touched.get(s) ?? new Set(); set.add(i); touched.set(s, set); }
    }
    for (const [s, set] of touched) for (const i of set) repaintRow(s, i);
  }

  // 수식 칸을 값으로 바꿀 때 원래 <c>(수식·캐시 값)와 화면 칸을 칸별로 쌓아 둔다. 되돌리기가 값 글자가 아니라 수식을 되살린다.
  const formulaTrail = new Map<string, { prev: Element; cell: CellObject | undefined; text: string }[]>();

  function writeCell(s: Sheet, r: number, c: number, text: string) {
    const path = paths.get(s.name)!;
    const el = cellEl(path, r, c, text !== '');
    const doc = pkg.part(path)!.doc;
    const num = NUM.test(text.trim()) ? Number(text.trim().replace(/,/g, '')) : NaN;
    if (el) {
      const f = child(el, S_NS, 'f');
      if (f) {
        const id = `${sheets.indexOf(s)}:${r}:${c}`;
        const old = (s.ws['!data'] as CellObject[][] | undefined)?.[r]?.[c];
        const list = formulaTrail.get(id) ?? [];
        list.push({ prev: el.cloneNode(true) as Element, cell: old ? { ...old } : undefined, text: editText(old) });
        formulaTrail.set(id, list);
        if (f.getAttribute('t') === 'shared' && f.hasAttribute('ref') && f.getAttribute('si') != null) promoteShared(path, el, f);
        dropChain = true;
        if (!toldFormula) { toldFormula = true; ui.toast(t("수식 칸은 값으로 바뀌어요")); }
      }
      for (const n of ['f', 'v', 'is']) for (const e of children(el, S_NS, n)) e.remove();
      for (const a of ['t', 'cm', 'vm']) el.removeAttribute(a);
      if (text !== '') {
        if (Number.isFinite(num)) {
          const v = doc.createElementNS(S_NS, qname(doc, 'v'));
          v.textContent = String(num);
          el.appendChild(v);
        } else {
          el.setAttribute('t', 'inlineStr');
          const is = doc.createElementNS(S_NS, qname(doc, 'is'));
          const t = doc.createElementNS(S_NS, qname(doc, 't'));
          if (/^\s|\s$|\n/.test(text)) t.setAttributeNS(XML_NS, 'xml:space', 'preserve');
          t.textContent = text;
          is.appendChild(t);
          el.appendChild(is);
        }
      }
      pkg.touch(path);
    }
    const value: CalcValue = text === '' ? null : Number.isFinite(num) ? num : text;
    calc?.setValue(s.name, r, c, el, value);
    edited.push({ sheet: s.name, r, c });
    // 화면용 SheetJS 칸(채움색 등 서식 s는 그대로 둔다).
    const data = (s.ws['!data'] ??= []) as CellObject[][];
    const old = data[r]?.[c];
    const cell: CellObject | undefined = text === ''
      ? (old?.s ? { t: 'z', s: old.s } as CellObject : undefined)
      : Number.isFinite(num) ? { t: 'n', v: num, w: text.trim() } : { t: 's', v: text, w: text };
    if (cell && old?.s) cell.s = old.s;
    (data[r] ??= [])[c] = cell as CellObject;
    changed = true;
  }

  const at = (pos: number[], size: number[], v: number) => {
    let lo = 0, hi = pos.length - 1, f = -1;
    while (lo <= hi) { const m = (lo + hi) >> 1; if (pos[m] <= v) { f = m; lo = m + 1; } else hi = m - 1; }
    return f >= 0 && v < pos[f] + size[f] ? f : -1;
  };

  // 칸 고칠 때 보여 줄 값: 숫자는 표시 형식 없는 원래 수, 글자는 그대로.
  const editText = (cell: CellObject | undefined) => (cell?.t === 'n' && typeof cell.v === 'number' ? String(cell.v) : cellText(cell));

  function hit(page: number, x: number, y: number): OfficeSpot | null {
    const s = sheets[page];
    if (!s || x < HEAD_W || y < HEAD_H) return null;
    let i = at(s.rowY, s.rowH, y);
    let j = at(s.colX, s.colW, x);
    if (i < 0 || j < 0) return null;
    let r = s.rows[i];
    let c = s.cols[j];
    if (s.skip.has(`${r},${c}`)) {
      // 병합에 덮인 칸: 병합의 첫 칸을 고친다.
      const m = (s.ws['!merges'] ?? []).find((g) => r >= g.s.r && r <= g.e.r && c >= g.s.c && c <= g.e.c);
      if (!m) return null;
      i = idx(s.rows, m.s.r); j = idx(s.cols, m.s.c);
      if (i < 0 || j < 0) return null;
      r = m.s.r; c = m.s.c;
    }
    const text = editText(cellAt(s.ws, r, c));
    // 칸 채우기 힌트: 같은 행 왼쪽에서 가장 가까운 글자, 없으면 바로 위 칸.
    let hint: string | null = null;
    for (let k = j - 1; k >= 0 && !hint; k--) hint = cellText(cellAt(s.ws, r, s.cols[k])).trim() || null;
    if (!hint && i > 0) hint = cellText(cellAt(s.ws, s.rows[i - 1], c)).trim() || null;
    return { id: `${page}:${r}:${c}`, text, rect: cellRect(s, i, j), hint, multiline: text.includes('\n') };
  }

  // 되돌리기: 이 칸이 수식이었다가 값으로 바뀐 것을 되돌리는 것이면 수식(과 캐시 값)을 되살린다. 아니면 값 쓰기.
  function undoText(id: string, text: string) {
    const [page, r, c] = id.split(':').map(Number);
    const s = sheets[page];
    const top = formulaTrail.get(id)?.at(-1);
    if (!s || !top || top.text !== text) { setText(id, text); return; }
    formulaTrail.get(id)!.pop();
    const path = paths.get(s.name)!;
    const cur = cellEl(path, r, c, true)!;
    const f = child(top.prev, S_NS, 'f');
    if (f && f.getAttribute('t') === 'shared' && f.hasAttribute('ref') && f.getAttribute('si') != null) {
      // 기준 칸이 값으로 바뀔 때 올라간 새 기준을 내리고 원래 기준으로 돌린다.
      const si = f.getAttribute('si');
      for (const e of Array.from(pkg.part(path)!.doc.getElementsByTagNameNS(S_NS, 'f'))) {
        if (e.getAttribute('t') === 'shared' && e.getAttribute('si') === si && e.hasAttribute('ref') && !cur.contains(e)) { e.textContent = ''; e.removeAttribute('ref'); }
      }
    }
    cur.replaceWith(top.prev);
    pkg.touch(path);
    dropChain = true; // 계산 순서표는 이미 걷었거나 걷는다
    changed = true;
    const data = (s.ws['!data'] ??= []) as CellObject[][];
    (data[r] ??= [])[c] = top.cell as CellObject;
    calc?.reload(s.name);
    edited.push({ sheet: s.name, r, c });
    const i = idx(s.rows, r);
    if (i >= 0) repaintRow(s, i);
    queueRecalc();
  }

  function setText(id: string, text: string) {
    const [page, r, c] = id.split(':').map(Number);
    const s = sheets[page];
    if (!s) return;
    writeCell(s, r, c, text);
    const i = idx(s.rows, r);
    if (i >= 0) repaintRow(s, i);
    queueRecalc();
  }

  // 모두 바꾸기: 찾기와 같은 칸(그린 범위, 표시 글자)에서 바꾼다. 수식 칸은 건너뛴다(계산 결과를 글자로 굳히지 않는다).
  function replaceAll(q: string, r: string): number {
    if (!q) return 0;
    let n = 0;
    sheets.forEach((s) => {
      const rowsTouched = new Set<number>();
      s.rows.forEach((row, i) => {
        s.cols.forEach((col) => {
          if (s.skip.has(`${row},${col}`)) return;
          const cell = cellAt(s.ws, row, col);
          if (!cell || cell.f) return;
          const t = cellText(cell);
          const count = t.match(findRe(q))?.length ?? 0;
          if (!count) return;
          // 표시 글자로 값을 덮어도 잃는 것이 없는 칸만: 글자 칸, 또는 표시 형식 없이 값 그대로 보이는 숫자.
          // 서식이 든 숫자·날짜·퍼센트는 표시 글자로 바꾸면 값과 형식을 잃으므로 건너뛴다.
          const plain = cell.t === 's' || (cell.t === 'n' && typeof cell.v === 'number' && String(cell.v) === t);
          if (!plain) return;
          writeCell(s, row, col, t.replace(findRe(q), () => r));
          n += count;
          rowsTouched.add(i);
        });
      });
      for (const i of rowsTouched) repaintRow(s, i);
    });
    if (n) queueRecalc();
    return n;
  }

  // 저장 직전: 다시 계산 표시와 계산 순서표 정리.
  function finishWorkbook() {
    const wbPart = pkg.part(wbPath);
    if (wbPart) {
      const doc = wbPart.doc;
      const root = doc.documentElement;
      let calc = doc.getElementsByTagNameNS(S_NS, 'calcPr')[0];
      if (!calc) {
        calc = doc.createElementNS(S_NS, qname(doc, 'calcPr'));
        const later = ['oleSize', 'customWorkbookViews', 'pivotCaches', 'smartTagPr', 'smartTagTypes', 'webPublishing', 'fileRecoveryPr', 'webPublishObjects', 'extLst'];
        let before: Element | null = null;
        for (let e = root.firstElementChild; e && !before; e = e.nextElementSibling) if (later.includes(e.localName)) before = e;
        root.insertBefore(calc, before);
      }
      if (calc.getAttribute('fullCalcOnLoad') !== '1') { calc.setAttribute('fullCalcOnLoad', '1'); pkg.touch(wbPath); }
    }
    if (dropChain) {
      dropChain = false;
      const chain = Object.keys(pkg.files).find((f) => /(^|\/)calcChain\.xml$/i.test(f) && pkg.has(f));
      if (chain) {
        pkg.remove(chain);
        const relPath = wbPath.replace(/[^/]+$/, (f) => `_rels/${f}.rels`);
        const rels = pkg.part(relPath);
        for (const e of Array.from(rels?.doc.getElementsByTagNameNS(REL_NS, 'Relationship') ?? [])) {
          if ((e.getAttribute('Type') ?? '').endsWith('/calcChain')) { e.remove(); pkg.touch(relPath); }
        }
        const ct = pkg.part('[Content_Types].xml');
        for (const e of Array.from(ct?.doc.getElementsByTagNameNS(CT_NS, 'Override') ?? [])) {
          if (e.getAttribute('PartName') === `/${chain}`) { e.remove(); pkg.touch('[Content_Types].xml'); }
        }
      }
    }
  }

  async function save(): Promise<Uint8Array> {
    await pending;
    if (changed) { finishWorkbook(); changed = false; }
    return pkg.bytes();
  }

  return { hit, setText, undoText, replaceAll, save };
}
