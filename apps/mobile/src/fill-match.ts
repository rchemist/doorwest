// 한 번에 채우기 칸 찾기 엔진. 화면은 없다 — 미리 보기 시트가 이 결과를 보여 준다.
// HWP 겉표에서 "라벨 칸 → 빈 칸" 쌍을, PDF에서는 양식 칸 목록을 찾아 무슨 항목에 누구 값인지를 돌려준다.
// 오탐이 늘 위험이라 사전과 규칙은 보수적으로 둔다. 주민번호·계좌는 애초에 항목이 아니다.
// 안쪽 표(칸 안 표)는 건드리지 않는다. 겉표의 칸만 값으로 노린다.
// 라벨 말 표·정규화는 fill-words.ts 하나에 있고 HWP·PDF·칩 힌트가 함께 쓴다.
import type { HwpDocument } from '@rhwp/core';
import type { FieldKey, SlotRole } from './people-types';
import { isRoleCell, labelKey, roleOf } from './fill-words.ts';

export { labelKey, roleOf };

/** 겉표의 빈 칸 하나를 가리키는 주소. 채우기(F1과 같은 경로)와 스크롤이 쓴다. */
export type CellTarget = { sec: number; para: number; control: number; cell: number };

export type FillSlot = {
  label: string; // 라벨 칸 글(문서에 적힌 그대로, 양끝 공백만 뗀다. 예: '성 명')
  key: FieldKey; // 무엇을 넣을지
  role: SlotRole; // 누구 값인지(학생·보호자·신청인). 모르면 null.
  target: CellTarget; // 채울 빈 칸
  page: number; // 빈 칸이 그려지는 쪽(스크롤용). 모르면 0.
};

/** PDF 양식 칸 하나를 가리키는 정보(fill-pdf의 입력). left는 왼쪽 라벨, above는 위쪽 가까운 제목/역할 글. */
export type PdfFieldInfo = {
  name: string;
  alt?: string;
  left?: string;
  above?: string;
  page: number;
  kind: 'text' | 'other'; // 글자 칸이 아니면 other(체크·라디오·목록 따위)
  empty: boolean; // 지금 값이 비어 있는 글자 칸만 채운다
};

export type PdfFillSlot = {
  label: string; // alt → 왼쪽 라벨 → 칸 이름 가운데 항목을 맞춘 글
  key: FieldKey;
  role: SlotRole;
  fieldName: string; // 값을 넣을 칸 이름
  page: number;
};

// ── 문서 읽기 ─────────────────────────────────────────────

// 표 하나를 가리키는 주소와 칸 수.
type TableRef = { sec: number; para: number; control: number; cellCount: number };

// 읽어 둔 칸 하나: 격자 위치와 칸 글, 빈 칸이 그려지는 쪽.
type RawCell = {
  cellIdx: number;
  row: number;
  col: number;
  rowSpan: number;
  colSpan: number;
  text: string;
  page: number;
};

// 칸의 모든 문단 글. 칸에 문단이 여럿일 수 있고, 성에 안 맞는 표를 위해 양을 제한한다.
function readCellText(doc: HwpDocument, t: TableRef, cell: number): string {
  let out = '';
  let paras = 0;
  try { paras = doc.getCellParagraphCount(t.sec, t.para, t.control, cell); } catch { return ''; }
  for (let p = 0; p < Math.min(paras, 8); p++) {
    try {
      const len = doc.getCellParagraphLength(t.sec, t.para, t.control, cell, p);
      if (len > 0) out += doc.getTextInCell(t.sec, t.para, t.control, cell, p, 0, Math.min(len, 200));
    } catch { /* 문단 하나를 못 읽어도 칸은 계속 읽는다 */ }
    if (out.length >= 200) break;
  }
  return out;
}

// 표의 칸을 행·열과 함께 읽는다. 칸 bbox(쪽 포함)가 기본이고, 못 얻으면 구조 조회로 행·열만(쪽은 0).
function readCells(doc: HwpDocument, t: TableRef): RawCell[] {
  type Bbox = { cellIdx: number; row: number; col: number; rowSpan?: number; colSpan?: number; pageIndex?: number };
  let bboxes: Bbox[] | null = null;
  try { bboxes = JSON.parse(doc.getTableCellBboxes(t.sec, t.para, t.control)) as Bbox[]; } catch { bboxes = null; }
  const cells: RawCell[] = [];
  for (let c = 0; c < t.cellCount; c++) {
    const b = bboxes?.find((k) => k.cellIdx === c);
    let row = 0;
    let col = 0;
    let rowSpan = 1;
    let colSpan = 1;
    let page = 0;
    if (b) {
      row = b.row;
      col = b.col;
      rowSpan = b.rowSpan ?? 1;
      colSpan = b.colSpan ?? 1;
      if (typeof b.pageIndex === 'number' && b.pageIndex >= 0) page = b.pageIndex;
    } else {
      try {
        const info = JSON.parse(doc.getCellInfo(t.sec, t.para, t.control, c)) as {
          row?: number; col?: number; rowSpan?: number; colSpan?: number;
        };
        row = info.row ?? 0;
        col = info.col ?? 0;
        rowSpan = info.rowSpan ?? 1;
        colSpan = info.colSpan ?? 1;
      } catch { /* 위치를 못 읽는 칸은 라벨 후보에서 뺀다 */ continue; }
    }
    cells.push({ cellIdx: c, row, col, rowSpan, colSpan, text: readCellText(doc, t, c), page });
  }
  cells.sort((a, b) => a.row - b.row || a.col - b.col);
  return cells;
}

// 표 바로 위 세 문단에서 가장 가까운 빈 적 없는 글로 역할을 본다("■ 학생 정보", "2. 보호자").
// 가까운 문단에 역할 말이 없으면 더 위도 본다. 셋 모두에게 없으면 null.
function contextRole(doc: HwpDocument, sec: number, para: number): SlotRole {
  for (let d = 1; d <= 3; d++) {
    const p = para - d;
    if (p < 0) break;
    try {
      const len = doc.getParagraphLength(sec, p);
      if (len <= 0) continue;
      const text = doc.getTextRange(sec, p, 0, Math.min(len, 120));
      if (!text.trim()) continue;
      const role = roleOf(text);
      if (role) return role;
    } catch { /* 위 문단을 못 읽으면 그 위로 */ }
  }
  return null;
}

// ── 칸 짝짓기 ─────────────────────────────────────────────

// 표 한 장에서 라벨→빈 칸 쌍을 찾는다. 값 칸은 같은 행의 가장 가까운 오른쪽 칸이 기본이고,
// 오른쪽이 또 라벨인 머리 행이거나 오른쪽이 없으면 바로 아래 칸이 값이다. 값은 반드시 비어 있어야 한다.
// 역할은 ①라벨 앞말 ②표 위 제목 ③같은 행의 역할 칸 ④윗줄에서 이어 받기 ⑤모름 순으로 정한다.
function slotsInTable(cells: RawCell[], ctx: SlotRole): FillSlot[] {
  const isLabel = (c: RawCell) => c.text.trim() !== '' && labelKey(c.text, true) !== null;
  const isEmpty = (c: RawCell) => /^\s*$/u.test(c.text);
  const valueOf = (c: RawCell): RawCell | null => {
    const right = cells
      .filter((k) => k.row === c.row && k.col > c.col + c.colSpan - 1)
      .sort((a, b) => a.col - b.col)[0];
    if (right && !isLabel(right)) return right;
    // 오른쪽이 없거나 또 라벨이면(머리 행) 바로 아래가 값이다.
    const belowRow = c.row + c.rowSpan;
    return cells.filter((k) => k.row === belowRow && k.col >= c.col)
      .sort((a, b) => a.col - b.col)[0] ?? null;
  };
  const slots: FillSlot[] = [];
  const used = new Set<number>(); // 같은 칸을 두 번 주지 않는다
  let rowRole: SlotRole = null; // 같은 표의 윗줄 역할("학생 성명" 다음 줄이 이어 받는다)
  const rows: RawCell[][] = [];
  for (const c of cells) {
    const last = rows[rows.length - 1];
    if (last && last[0].row === c.row) last.push(c);
    else rows.push([c]);
  }
  for (const rowCells of rows) {
    // 글이 곧 역할 말인 칸("학생") — 같은 행 라벨의 역할(③)이자 다음 줄이 이어 받을 근거다.
    const roleCells = rowCells.filter((c) => isRoleCell(c.text));
    for (const c of rowCells) {
      if (!isLabel(c)) continue;
      const v = valueOf(c);
      if (!v || used.has(v.cellIdx) || !isEmpty(v)) continue;
      const roleCell = roleCells.filter((k) => k.cellIdx !== c.cellIdx).sort((a, b) => a.col - b.col)[0];
      const role = roleOf(c.text) ?? ctx ?? (roleCell ? roleOf(roleCell.text) : null) ?? rowRole;
      const key = labelKey(c.text, role === 'student');
      if (!key) continue; // 라벨 판정과 채움 사이에 사전이 달라질 일은 없으나, 안전으로 한 번 더 본다
      used.add(v.cellIdx);
      slots.push({
        label: c.text.trim(),
        key,
        role,
        target: { sec: 0, para: 0, control: 0, cell: v.cellIdx }, // sec·para·control은 호출부가 채운다
        page: v.page,
      });
    }
    // 이 행의 역할 말을 다음 줄이 이어 받는다(라벨 앞말·역할 칸 모두).
    for (const rc of roleCells) rowRole = roleOf(rc.text) ?? rowRole;
    for (const c of rowCells) {
      if (isLabel(c)) {
        const r = roleOf(c.text);
        if (r) rowRole = r;
      }
    }
  }
  return slots;
}

/** 채울 수 있는 빈 칸을 모두 찾는다. 절대 던지지 않는다 — 읽다가 막히면 빈 목록을 돌려준다. */
export function findHwpSlots(doc: HwpDocument): FillSlot[] {
  try {
    const slots: FillSlot[] = [];
    const secs = doc.getSectionCount();
    for (let sec = 0; sec < secs; sec++) {
      let paras = 0;
      try { paras = doc.getParagraphCount(sec); } catch { continue; }
      for (let para = 0; para < paras; para++) {
        // 문단이 가진 컨트롤 수. 이 조회가 막히는 문단은 표도 없다고 본다.
        let ctrlCount = 0;
        try {
          const psn: unknown = JSON.parse(doc.getControlTextPositions(sec, para));
          ctrlCount = Array.isArray(psn) ? psn.length : 0;
        } catch { ctrlCount = 0; }
        for (let ci = 0; ci < ctrlCount; ci++) {
          // 표가 아닌 컨트롤(구역 정의·그림 따위)은 차원 조회가 막힌다 — 그 말은 건너뛴다.
          let dims: { cellCount?: number } | null = null;
          try { dims = JSON.parse(doc.getTableDimensions(sec, para, ci)) as { cellCount?: number }; } catch { dims = null; }
          const cellCount = dims?.cellCount ?? 0;
          if (cellCount <= 0) continue;
          const ctx = contextRole(doc, sec, para);
          const cells = readCells(doc, { sec, para, control: ci, cellCount });
          for (const s of slotsInTable(cells, ctx)) {
            slots.push({ ...s, target: { sec, para, control: ci, cell: s.target.cell } });
          }
        }
      }
    }
    return slots;
  } catch {
    return []; // 읽다가 막히면 빈 목록. 채우기 줄은 조용히 사라진다.
  }
}

// ── PDF 양식 칸 ───────────────────────────────────────────

// 칸 이름("student_name", "parentPhone[0]")을 라벨처럼: _, ., 대괄호·숫자, camelCase를 공백으로 푼다.
function expandPdfName(name: string): string {
  return name
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2')
    .replace(/[_.\[\]]+/g, ' ')
    .replace(/[0-9]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

/** PDF 양식 칸에서 채울 빈 글자 칸을 찾는다. 절대 던지지 않는다 — 막히면 빈 목록. */
export function findPdfSlots(fields: PdfFieldInfo[]): PdfFillSlot[] {
  try {
    const out: PdfFillSlot[] = [];
    const seen = new Set<string>(); // 같은 이름 칸(라디오 묶음 따위)은 한 번만
    for (const f of fields) {
      if (!f || f.kind !== 'text' || !f.empty || seen.has(f.name)) continue;
      seen.add(f.name);
      // 라벨 후보 순서: 보조 이름(alt) → 왼쪽 라벨 → 칸 이름(이름은 공백으로 풀어서).
      const cands = [f.alt ?? '', f.left ?? '', expandPdfName(f.name)]
        .map((s) => s.trim())
        .filter((s) => s !== '');
      if (!cands.length) continue;
      // 역할은 라벨 앞말이 먼저, 없으면 위쪽 가까운 제목·역할 글(above).
      const role = roleOf(cands[0]) ?? (f.above ? roleOf(f.above) : null) ?? null;
      const childLike = role === 'student';
      let label = '';
      let key: FieldKey | null = null;
      for (const c of cands) {
        const k = labelKey(c, childLike);
        if (k) {
          label = c.trim();
          key = k;
          break;
        }
      }
      if (!key) continue;
      out.push({ label, key, role, fieldName: f.name, page: f.page });
    }
    return out;
  } catch {
    return [];
  }
}
