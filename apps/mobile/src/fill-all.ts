// 한 번에 채우기: 문서의 빈 칸을 찾아 가족 정보로 미리 보기 시트를 띄우고, 한 번에 넣는다.
import type { HwpDocument } from '@rhwp/core';
import { findHwpSlots, type FillSlot, type PdfFillSlot } from './fill-match';
import { filledValue, people, personDisplay } from './myinfo';
import type { Person } from './people-types';
import { cellParaEmpty, matchCellTextShape, type CellStep } from './cell-shape';
import { t } from './i18n.ts';

/** 시트가 다루는 칸: HWP 빈 칸이거나 PDF 양식 칸. 'fieldName'이 있으면 PDF다. */
export type FillAny = FillSlot | PdfFillSlot;

/** HWP 칸인지(PDF 칸이 아닌지). */
export const isPdfSlot = (s: FillAny): s is PdfFillSlot => 'fieldName' in s;

export type FillDeps = {
  doc: () => HwpDocument | null;
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
  toast: (msg: string) => void;
  recordEdit: (doc: HwpDocument) => void;
  afterEdit: () => void; // 다시 그리기·저장 표시
  scrollToPage: (page: number) => void;
  /** PDF 칸에 값을 넣는다(한 번에, 되돌리기 한 칸). 넣은 칸 수를 돌려준다. HWP만이면 없어도 된다. */
  fillPdfValues?: (vals: { fieldName: string; value: string }[]) => number;
};

const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');

// 기호 글자(→ ▾ ☑ ☐) 대신 인라인 SVG 아이콘(2026-11-26 규칙): currentColor, 크기는 app.css에서 글자 크기를 따른다.
const ARROW = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h14"/><path d="m13 6 6 6-6 6"/></svg>';
const CHEV = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>';
const ON_ICON = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3.5" y="3.5" width="17" height="17" rx="4"/><path d="m8 12.5 3 3 5.5-6.5"/></svg>';
const OFF_ICON = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><rect x="3.5" y="3.5" width="17" height="17" rx="4"/></svg>';

/** 이 문서에서 채울 수 있는 빈 칸(실패하면 빈 목록). */
export function scanSlots(doc: HwpDocument): FillSlot[] {
  try { return findHwpSlots(doc); } catch { return []; }
}

// 칸의 역할 → 기본 사람: 학생은 첫 아이, 그 밖은 '나'.
function defaultPerson(role: FillAny['role'], ppl: Person[]): Person {
  if (role === 'student') return ppl.find((p) => p.relation === 'child') ?? ppl[0];
  return ppl[0];
}

// noChild: 학생 칸인데 아이가 없어 '나'로 대신 잡힌 줄. 부모 이름이 학생 칸에 들어가지 않게 처음엔 끈다.
type Row = { slot: FillAny; person: Person; on: boolean; noChild: boolean };

function valueOf(r: Row): string { return filledValue(r.person, r.slot.key); }

export function openFillSheet(deps: FillDeps, slots: FillAny[]) {
  const ppl = people();
  const rows: Row[] = slots.map((slot) => {
    const person = defaultPerson(slot.role, ppl);
    const noChild = slot.role === 'student' && person.relation !== 'child';
    return { slot, person, on: !noChild && !!filledValue(person, slot.key), noChild };
  });
  const html = () => {
    const n = rows.filter((r) => r.on && valueOf(r)).length;
    const total = rows.length;
    // 영문은 단수·복수를 가린다(1 field / N fields). ko는 원래 문장 그대로.
    const title = t("이 서류에서 {n}칸을 채울 수 있어요", { n: total });
    const goLabel = t("{n}칸 채우기", { n });
    return `<h2>${esc(title)}</h2>
      <div class="group">${rows.map((r, i) => {
        const v = valueOf(r);
        return `<div class="row fa-row" data-i="${i}">
          <button type="button" class="fa-go grow" data-i="${i}"><span class="t">${esc(r.slot.label)}</span>
            <span class="s">${ARROW} ${r.noChild && !r.on ? esc(t("아이 정보가 없어요 · 내 정보에서 아이를 넣어요")) : v ? esc(v) : esc(t("(비어 있음)"))}</span></button>
          ${ppl.length > 1 ? `<button type="button" class="mi-chip fa-who" data-i="${i}">${esc(personDisplay(r.person))}${CHEV}</button>` : ''}
          <button type="button" class="fa-on" data-i="${i}" role="switch" aria-checked="${r.on && !!v}" aria-label="${esc(t("{label} 채우기", { label: r.slot.label }))}" ${v ? '' : 'disabled'}>${r.on && v ? ON_ICON : OFF_ICON}</button>
        </div>`;
      }).join('')}</div>
      <button type="button" class="cap primary" id="fa-go" ${n ? '' : 'disabled'}>${esc(goLabel)}</button>`;
  };
  const draw = (root: HTMLElement) => {
    root.innerHTML = '<div class="grab"></div>' + html();
    root.querySelectorAll<HTMLElement>('.fa-on').forEach((b) => b.addEventListener('click', () => { const r = rows[+b.dataset.i!]; r.on = !r.on; draw(root); }));
    root.querySelectorAll<HTMLElement>('.fa-who').forEach((b) => b.addEventListener('click', () => {
      const r = rows[+b.dataset.i!];
      r.person = ppl[(ppl.indexOf(r.person) + 1) % ppl.length];
      r.noChild = false; // 사람을 직접 골랐다
      r.on = !!valueOf(r);
      draw(root);
    }));
    root.querySelectorAll<HTMLElement>('.fa-go').forEach((b) => b.addEventListener('click', () => deps.scrollToPage(rows[+b.dataset.i!].slot.page)));
    root.querySelector('#fa-go')?.addEventListener('click', () => apply(deps, rows));
  };
  deps.openSheet('', draw);
}

function apply(deps: FillDeps, rows: Row[]) {
  const todo = rows.filter((r) => r.on && valueOf(r));
  if (!todo.length) return;
  const hwp = todo.filter((r) => !isPdfSlot(r.slot));
  const pdf = todo.filter((r) => isPdfSlot(r.slot));
  let done = 0;
  // HWP 칸은 예전 길 그대로(전부 되돌리기 한 칸).
  if (hwp.length) {
    const doc = deps.doc();
    if (doc) {
      deps.recordEdit(doc); // 전부 되돌리기 한 칸
      for (const r of hwp) {
        const { sec, para, control, cell } = (r.slot as FillSlot).target;
        const path: CellStep[] = [{ controlIndex: control, cellIndex: cell, cellParaIndex: 0 }];
        const text = valueOf(r);
        try {
          const wasEmpty = cellParaEmpty(doc, sec, para, path);
          const res = JSON.parse(doc.insertTextInCellByPath(sec, para, JSON.stringify(path), 0, text));
          if (res.ok === false) continue;
          matchCellTextShape(doc, sec, para, path, 0, text.length, wasEmpty);
          done++;
        } catch { /* 이 칸만 건너뛴다 */ }
      }
    }
  }
  // PDF 칸은 pdf-edit가 내보내는 새 함수로 한 번에 넣는다(되돌리기 한 칸은 그쪽이 묶는다).
  if (pdf.length && deps.fillPdfValues) {
    try {
      done += deps.fillPdfValues(pdf.map((r) => ({
        fieldName: (r.slot as PdfFillSlot).fieldName,
        value: valueOf(r),
      })));
    } catch { /* PDF 넣기가 막히면 HWP 결과만 살린다 */ }
  }
  deps.closeSheet();
  deps.afterEdit();
  deps.toast(done
    ? t("{done}칸을 채웠어요. 되돌리기 한 번으로 취소돼요", { done })
    : t("채우지 못했어요"));
}
