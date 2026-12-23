// 내 정보: 나와 가족의 이름·학교 따위를 이 폰에만 저장해 두고, 칸을 고칠 때 한 번에
// 채워 넣는 칩. 서버로 나가는 길은 없다.
// 저장 규칙은 people-store.ts(순수 로직), 항목·관계 이름은 people-types.ts가 품고 있다.
import './people.css';
import type { HwpDocument } from '@rhwp/core';
import { ADULT_KEYS, CHILD_KEYS } from './people-types';
import type { FieldKey, Person, Relation } from './people-types';
import { docPerson, loadPeople, newPersonId, personTitle, purgeLegacyMyInfo, savePeople, setDocPerson } from './people-store';
import { getLocale, t } from './i18n.ts';
import { formatFieldValue } from './field-format.ts';

export { personTitle }; // 고른 사람의 칩·목록 이름이 필요한 곳(보내기 따위)에서 쓴다.

// main.ts가 가진 시트·말풍선·설정 화면을 그대로 빌려 쓴다.
type SheetDeps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  toast: (msg: string) => void;
  back: () => void; // 저장 뒤에 돌아갈 화면(설정 시트)
};

// localStorage가 막힌 환경에서도 앱이 망가지지 않게 한다. main.ts의 store와 같은 방식.
const store = {
  get: (k: string) => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k: string, v: string) => { try { localStorage.setItem(k, v); } catch { /* 못 기억해도 앱은 산다 */ } },
};

const CHEVRON = '<svg class="chev" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 6l6 6-6 6"/></svg>';

// 칸에 붙일 예시·자판. 라벨은 people-types.ts의 FIELD_LABEL 하나를 쓴다.
const FIELD_DEFS: Record<FieldKey, { placeholder: string; inputmode?: 'text' | 'numeric' | 'tel' | 'email'; autocomplete?: string }> = {
  name: { placeholder: t("예) 김하늘"), autocomplete: 'name' },
  birth: { placeholder: t("예) 1999-01-31"), inputmode: 'numeric', autocomplete: 'bday' },
  phone: { placeholder: t("예) 010-1234-5678"), inputmode: 'tel', autocomplete: 'tel' },
  email: { placeholder: t("예) me@example.com"), inputmode: 'email', autocomplete: 'email' },
  address: { placeholder: t("예) 서울특별시 중구 세종대로 110"), autocomplete: 'street-address' },
  org: { placeholder: t("예) 도어대학교"), autocomplete: 'organization' },
  title: { placeholder: t("예) 부장"), autocomplete: 'organization-title' },
  school: { placeholder: t("예) 도어초등학교"), autocomplete: 'organization' },
  grade: { placeholder: t("예) 3"), inputmode: 'numeric' },
  klass: { placeholder: t("예) 2"), inputmode: 'numeric' },
  number: { placeholder: t("예) 15"), inputmode: 'numeric' },
};

const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');

// 화면 표시용 라벨 번역(리터럴 키만). people-types의 라벨 상수는 한국어 그대로 둔다(그 파일 주석).
const FIELD_T: Record<FieldKey, string> = {
  name: t("이름"), birth: t("생년월일"), phone: t("휴대전화"), email: t("이메일"), address: t("주소"),
  org: t("소속"), title: t("직위"), school: t("학교"), grade: t("학년"), klass: t("반"), number: t("번호"),
};
const RELATION_T: Record<Relation, string> = { me: t("나"), child: t("아이"), spouse: t("배우자"), parent: t("부모"), other: t("기타") };

/** 화면에 보이는 사람 이름. personTitle()의 번역판이다(ko는 바이트 단위로 같다). */
export function personDisplay(p: Person): string {
  if (p.relation === 'me') return t("나");
  const label = RELATION_T[p.relation] ?? RELATION_T.other;
  const name = (p.fields.name ?? '').trim();
  return name ? `${label} · ${name}` : label;
}

// ── 읽고 쓰는 문 ───────────────────────────────────────────
/** 이 폰에 저장된 사람들. '나'가 늘 맨 앞이다. */
export const people = () => loadPeople(store);

export function personById(id: string): Person | undefined {
  return loadPeople(store).find((p) => p.id === id);
}

/** 사람의 채워진 값. 빈 칸은 저장하지 않은 것과 같아 빈 글자. */
// 칸에 넣을 값: 숫자만 적어 둔 휴대전화·생년월일은 서류 꼴로 바꿔 넣는다(field-format.ts).
export const filledValue = (p: Person, key: FieldKey): string => formatFieldValue(key, p.fields[key] ?? '', getLocale());

// 아이는 학교·학년·반·번호, 어른(나 포함)은 소속·직위 칸을 가진다.
const keysOf = (p: { relation: Relation }): FieldKey[] => (p.relation === 'child' ? CHILD_KEYS : ADULT_KEYS);

// 지금 칩 줄이 몸담는 문서. main.ts가 문서를 열고 닫을 때 setChipDoc으로 알려 준다.
let chipDocId: string | null = null;
export function setChipDoc(docId: string | null): void { chipDocId = docId; }

// 이 문서에 마지막으로 고른 사람. 기억이 없거나 지워진 사람이면 '나'.
function chipPerson(): Person {
  const ppl = loadPeople(store);
  return ppl.find((p) => p.id === docPerson(store, chipDocId)) ?? ppl[0];
}

/** 이 문서에 고른 사람의 이름(없으면 빈 글자). 보낼 때 파일 이름 뒤에 붙인다. */
export const myName = () => filledValue(chipPerson(), 'name');

// ── 칸 채우기 칩이 쓰는 라벨 맞추기 ─────────────────────────

// ── 칸 채우기 칩이 쓰는 라벨 맞추기 ─────────────────────────
// 라벨 말 표·정규화는 fill-words.ts 하나에 있고 한 번에 채우기와 함께 쓴다.
// pickFieldHint는 pdf-edit.ts도 import하므로 여기서 다시 내보낸다.
export { pickFieldHint } from './fill-words.ts';
import { hintLabelKey } from './fill-words.ts';

// 라벨 글자와 사람(아이 여부)으로 칩을 앞세울 항목을 정한다. 채워진 항목만 칩이 된다.
function hintKey(hint: string | null, p: Person): FieldKey | null {
  if (!hint) return null;
  const key = p.relation === 'child'
    ? (hintLabelKey(hint, true) ?? hintLabelKey(hint, false))
    : hintLabelKey(hint, false);
  return key && filledValue(p, key) ? key : null;
}

// openInput이 히트테스트로 얻는 값 중 칸 읽기에 필요한 것만.
type CellHit = {
  sectionIndex: number;
  parentParaIndex?: number;
  controlIndex?: number;
  cellIndex?: number;
  cellPath?: { controlIndex: number; cellIndex: number; cellParaIndex: number }[];
};

// 지금 고치는 칸 바로 왼쪽 칸의 라벨 글자를 rhwp로 읽어 온다. 못 읽으면 힌트 없이 진행한다.
export function cellLabelHint(doc: HwpDocument, hit: CellHit, pageIdx: number): string | null {
  try {
    if (!hit.cellPath || hit.cellPath.length !== 1) return null; // 겉표의 칸만 (안쪽 표는 좌표 조회가 따로 필요하다)
    if (hit.controlIndex === undefined || hit.parentParaIndex === undefined) return null;
    const cells = JSON.parse(
      doc.getTableCellBboxesAtPage(hit.sectionIndex, hit.parentParaIndex, hit.controlIndex, pageIdx),
    ) as { cellIdx: number; row: number; col: number }[];
    const cur = cells.find((c) => c.cellIdx === hit.cellIndex);
    if (!cur) return null;
    // 같은 행에서 지금 칸보다 왼쪽(열이 작은) 가장 가까운 칸이 라벨이다. 칸 합침은 무시한다.
    let left: { cellIdx: number; col: number } | null = null;
    for (const c of cells) {
      if (c.row !== cur.row || c.col >= cur.col) continue;
      if (!left || c.col > left.col) left = c;
    }
    if (!left) return null;
    return doc.getTextInCell(hit.sectionIndex, hit.parentParaIndex, hit.controlIndex, left.cellIdx, 0, 0, 120) || null;
  } catch { return null; }
}

let strip: HTMLElement | null = null;

// 사람 바꾸기 칩(나 ▾): 누르면 채워 둔 다음 사람으로 돌아가고, 그 사람이 이 문서에 기억된다.
// 팝업 대신 돌려서 칩을 다시 그린다 — 시트를 띄우면 자판이 내려가기 때문이다.
function whoChip(input: HTMLInputElement, labelHint: string | null, ppl: Person[], cur: Person): HTMLButtonElement {
  const chip = document.createElement('button');
  chip.type = 'button';
  chip.className = 'mi-chip who';
  chip.setAttribute('aria-label', t("이 서류에 채울 사람 바꾸기"));
  const b = document.createElement('b');
  b.textContent = personDisplay(cur);
  const arrow = document.createElement('span');
  // 기호 글자(▾) 대신 인라인 SVG 아이콘(2026-11-26 규칙): 크기는 app.css에서 글자 크기를 따른다.
  arrow.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>';
  chip.append(b, arrow);
  chip.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    const filled = ppl.filter((q) => keysOf(q).some((k) => filledValue(q, k)));
    if (filled.length < 2) return; // 채워 둔 사람이 나 하나뿐이면 돌릴 것도 없다.
    const at = filled.findIndex((q) => q.id === cur.id);
    const next = filled[(at + 1) % filled.length]; // 지금 사람 뒤에서부터 돌린다(없으면 맨 앞).
    if (!next || next.id === cur.id) return;
    setDocPerson(store, chipDocId, next.id);
    showFillChips(input, labelHint); // 칩을 그 자리에서 다시 그린다.
    input.focus();
  });
  // iOS는 터치 뒤 따라오는 mousedown에서 포커스를 옮기므로 이것도 막아 입력 칸이 닫히지 않게 한다.
  chip.addEventListener('mousedown', (e) => e.preventDefault());
  return chip;
}

// 고치는 입력 칸 위(화면 맨 아래)에 칩을 띄운다. labelHint는 칸 왼쪽 라벨 글자(없으면 null).
// 칩은 이 문서에 고른 사람(docPerson)의 채워진 값에서 온다. 사람이 둘 이상이면 맨 왼쪽에
// 사람 바꾸기 칩(나 ▾)이 붙는다.
export function showFillChips(input: HTMLInputElement, labelHint: string | null) {
  hideFillChips();
  const ppl = loadPeople(store);
  const p = chipPerson();
  const keys = keysOf(p).filter((k) => filledValue(p, k));
  const multi = ppl.length > 1;
  if (!keys.length && !multi) return; // 채워 둔 값이 없고 사람이 하나면 아무것도 띄우지 않는다.
  const hitKey = hintKey(labelHint, p);
  const order = hitKey ? [hitKey, ...keys.filter((k) => k !== hitKey)] : keys;
  const bar = document.createElement('div');
  bar.className = 'mi-chips';
  bar.setAttribute('role', 'toolbar');
  bar.setAttribute('aria-label', t("내 정보 채우기"));
  if (multi) bar.appendChild(whoChip(input, labelHint, ppl, p));
  for (const key of order) {
    const chip = document.createElement('button');
    chip.type = 'button';
    chip.className = key === hitKey ? 'mi-chip hot' : 'mi-chip';
    chip.setAttribute('aria-label', t("{label}에 저장한 값 넣기", { label: FIELD_T[key] }));
    const b = document.createElement('b');
    b.textContent = FIELD_T[key];
    const span = document.createElement('span');
    span.textContent = filledValue(p, key);
    chip.append(b, span);
    // pointerdown에서 기본 동작을 막아 입력 칸의 포커스가 새지 않게 한다.
    chip.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      const v = filledValue(p, key);
      const cur = input.value.trimEnd();
      input.value = cur ? `${cur} ${v}` : v;
      input.focus();
    });
    chip.addEventListener('mousedown', (e) => e.preventDefault());
    bar.appendChild(chip);
  }
  document.body.appendChild(bar);
  strip = bar;
}

export function hideFillChips() {
  strip?.remove();
  strip = null;
}

// ── 설정 안의 내 정보: 사람 목록 ───────────────────────────

// 설정 시트 "내 정보" 행의 부제목: 나의 이름이나 "아직 없음", 다른 사람이 있으면 '외 N명'.
export function settingsRowSubtitle(): string {
  const ppl = loadPeople(store);
  const base = esc(filledValue(ppl[0], 'name') || t("아직 없음"));
  const others = ppl.length - 1;
  return others > 0 ? t("{base} 외 {n}명", { base, n: others }) : base;
}

// 목록 행의 부제목: 아이는 학교·학년(반), 어른은 소속. 없으면 전화, 그것도 없으면 빈 글자.
function personSubtitle(p: Person): string {
  if (p.relation === 'me') return filledValue(p, 'name') || t("아직 없음");
  if (p.relation === 'child') {
    const school = filledValue(p, 'school');
    const grade = filledValue(p, 'grade');
    const klass = filledValue(p, 'klass');
    if (getLocale() !== 'ko') {
      const g = grade ? t("{grade}학년", { grade }) + (klass ? ` ${t("{klass}반", { klass })}` : '') : '';
      const bits = [school, g].filter(Boolean).join(' ');
      return bits || filledValue(p, 'phone');
    }
    const bits = [school, grade ? `${grade}학년${klass ? ` ${klass}반` : ''}` : ''].filter(Boolean).join(' ');
    return bits || filledValue(p, 'phone');
  }
  return filledValue(p, 'org') || filledValue(p, 'phone');
}

// 설정 → 내 정보: 사람 목록. 행을 누르면 그 사람을 고치는 시트로.
export function openMyInfoSheet(deps: SheetDeps) {
  const ppl = loadPeople(store);
  deps.openSheet(
    `<h2>${t("내 정보")}</h2>
     <div class="group">
       ${ppl.map((p) => `
         <button type="button" class="row" data-id="${esc(p.id)}">
           <span class="grow"><span class="t">${esc(personDisplay(p))}</span><span class="s">${esc(personSubtitle(p))}</span></span>
           ${CHEVRON}
         </button>`).join('')}
       <button type="button" class="row" data-act="add"><span class="grow"><span class="t">+ ${t("사람 추가")}</span></span></button>
     </div>
     <p class="foot">${t("이 정보는 이 폰에만 저장돼요.")}</p>`,
    (root) => {
      root.querySelectorAll<HTMLButtonElement>('.row[data-id]').forEach((row) => {
        row.addEventListener('click', () => {
          const p = ppl.find((q) => q.id === row.dataset.id);
          if (p) openPersonSheet(deps, p);
        });
      });
      root.querySelector('[data-act="add"]')?.addEventListener('click', () => {
        // 새 사람은 저장을 눌러야 목록에 남는다. 아이 양식을 가장 많이 쓰므로 관계 기본은 아이.
        openPersonSheet(deps, { id: newPersonId(), relation: 'child', fields: {} }, true);
      });
    },
  );
}

// 사람 시트: 관계를 고르면 칸이 바뀐다(아이는 학교·학년·반·번호, 어른은 소속·직위).
// 적던 글자는 초안(draft)에 두었다가 저장 때 한 번에 넣으므로, 관계를 바꿔 다시 그려도 남는다.
function openPersonSheet(deps: SheetDeps, base: Person, isNew = false) {
  const isMe = base.id === 'me';
  const RELATION_CHOICES: Relation[] = ['child', 'spouse', 'parent', 'other'];
  let relation: Relation = base.relation;
  const draft: Person = { id: base.id, relation, fields: { ...base.fields } };

  // 화면에 보이는 입력 칸을 초안으로 옮긴다. 지금 관계의 칸만 옮긴다.
  const harvest = (root: HTMLElement) => {
    for (const key of keysOf(draft)) {
      const el = root.querySelector<HTMLInputElement>(`#mi-${key}`);
      if (el) draft.fields[key] = el.value.trim();
    }
  };

  const render = () => {
    draft.relation = relation;
    deps.openSheet(
      `<h2>${esc(isMe ? t("나") : personDisplay(draft))}</h2>
       ${isMe ? '' : `
       <div class="box mi-field">
         <label>${t("관계")}</label>
         <div class="mi-seg" role="group" aria-label="${t("관계")}">
           ${RELATION_CHOICES.map((r) => `<button type="button" data-rel="${r}" aria-pressed="${r === relation}">${RELATION_T[r]}</button>`).join('')}
         </div>
       </div>`}
       <div class="group">
         ${keysOf(draft).map((key) => {
          const def = FIELD_DEFS[key];
          return `
           <div class="box mi-field">
             <label for="mi-${key}">${FIELD_T[key]}</label>
             <input id="mi-${key}" type="text" inputmode="${def.inputmode ?? 'text'}"
               autocomplete="${def.autocomplete ?? 'off'}" placeholder="${def.placeholder}"
               value="${esc(filledValue(draft, key))}" />
           </div>`;
        }).join('')}
       </div>
       <button type="button" class="mi-save" data-act="save">${t("저장")}</button>
       ${isMe
        ? `<button type="button" class="mi-clear" data-act="clear">${t("모두 지우기")}</button>`
        : isNew ? '' : `<button type="button" class="mi-clear" data-act="remove">${t("이 사람 지우기")}</button>`}
       <p class="foot">${t("이 정보는 이 폰에만 저장돼요.")}</p>`,
      (root) => {
        root.querySelectorAll<HTMLButtonElement>('[data-rel]').forEach((btn) => {
          btn.addEventListener('click', () => {
            if (!btn.dataset.rel || btn.dataset.rel === relation) return;
            harvest(root); // 공통 항목(이름·생년월일 따위)은 관계를 바꿔도 그대로 남는다.
            relation = btn.dataset.rel as Relation;
            render();
          });
        });
        root.querySelector('[data-act="save"]')?.addEventListener('click', () => {
          harvest(root);
          draft.relation = relation;
          const ppl = loadPeople(store);
          const at = ppl.findIndex((q) => q.id === draft.id);
          if (isNew) while (ppl.some((q) => q.id === draft.id)) draft.id = newPersonId();
          if (at >= 0) ppl[at] = draft;
          else ppl.push(draft); // 새 사람은 '나' 뒤에 붙는다.
          savePeople(store, ppl);
          deps.toast(t("저장했어요"));
          openMyInfoSheet(deps); // 목록으로 돌아가면 부제목도 새 이름으로 바뀐다.
        });
        root.querySelector('[data-act="clear"]')?.addEventListener('click', () => {
          savePeople(store, loadPeople(store).map((q) => (q.id === 'me' ? { ...q, fields: {} } : q)));
          purgeLegacyMyInfo(store); // 옛 v1 사본(평문)도 함께 비운다
          draft.fields = {};
          deps.toast(t("지웠어요"));
          render(); // 빈 폼으로 다시 그린다.
        });
        root.querySelector('[data-act="remove"]')?.addEventListener('click', () => {
          savePeople(store, loadPeople(store).filter((q) => q.id !== draft.id));
          if (draft.id === 'me') purgeLegacyMyInfo(store);
          deps.toast(t("지웠어요"));
          openMyInfoSheet(deps);
        });
      },
    );
  };
  render();
}
