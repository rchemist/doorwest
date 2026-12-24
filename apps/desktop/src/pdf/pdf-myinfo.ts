// 내 정보: 이 컴퓨터에만 저장해 두고(localStorage), 칸에 적을 때 골라 넣거나 한 번에 채운다.
// 저장 형식·칸 맞추기는 폰 앱과 같은 모듈이다. 서버로 나가는 길은 없다.
import { formatFieldValue } from '../../../mobile/src/field-format';
import type { PdfFillSlot } from '../../../mobile/src/fill-match';
import { hintLabelKey } from '../../../mobile/src/fill-words';
import { loadPeople, newPersonId, savePeople, type KVStore } from '../../../mobile/src/people-store';
import { ADULT_KEYS, CHILD_KEYS, type FieldKey, type Person, type Relation, type SlotRole } from '../../../mobile/src/people-types';
import { notice } from '../dialog';
import { currentLang, t } from '../i18n';

const store: KVStore = {
  get: (k) => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k, v) => { try { localStorage.setItem(k, v); } catch { /* 기억만 못 한다 */ } },
};

const fieldLabel = (key: FieldKey): string => ({
  name: t('이름'), birth: t('생년월일'), phone: t('휴대전화'), email: t('이메일'), address: t('주소'),
  org: t('소속'), title: t('직위'), school: t('학교'), grade: t('학년'), klass: t('반'), number: t('번호'),
})[key];

const relationLabel = (r: Relation): string => ({ me: t('나'), child: t('아이'), spouse: t('배우자'), parent: t('부모'), other: t('기타') })[r];

const personName = (p: Person): string => {
  const name = (p.fields.name ?? '').trim();
  return p.relation === 'me' || !name ? relationLabel(p.relation) : `${relationLabel(p.relation)} · ${name}`;
};

const valueOf = (p: Person, key: FieldKey): string => formatFieldValue(key, p.fields[key] ?? '', currentLang());
const keysOf = (p: Person): FieldKey[] => (p.relation === 'child' ? CHILD_KEYS : ADULT_KEYS);

/** 지금 고른 사람(제안 목록을 여는 동안 기억한다). */
let who = 'me';

/** 칸 아래 제안 목록. 채워 둔 값이 하나도 없으면 null. */
export function suggestionList(hint: string | null, pick: (value: string) => void): HTMLElement | null {
  const people = loadPeople(store).filter((p) => keysOf(p).some((k) => valueOf(p, k)));
  if (!people.length) return null;
  const box = document.createElement('div');
  box.className = 'pdf-suggest';
  box.setAttribute('role', 'listbox');
  // 누르는 동안 입력 칸의 초점을 지킨다.
  box.addEventListener('pointerdown', (e) => e.preventDefault());
  box.addEventListener('mousedown', (e) => e.preventDefault());
  const draw = (): void => {
    const person = people.find((p) => p.id === who) ?? people[0];
    box.replaceChildren();
    if (people.length > 1) {
      const row = document.createElement('div');
      row.className = 'pdf-suggest-who';
      for (const p of people) {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = p === person ? 'on' : '';
        b.textContent = personName(p);
        b.addEventListener('click', () => {
          who = p.id;
          draw();
        });
        row.append(b);
      }
      box.append(row);
    }
    const first = hint ? hintLabelKey(hint, person.relation === 'child') : null;
    const keys = keysOf(person).filter((k) => valueOf(person, k)).sort((a, b) => Number(b === first) - Number(a === first));
    for (const key of keys) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'pdf-suggest-item';
      b.setAttribute('role', 'option');
      const label = document.createElement('span');
      label.textContent = fieldLabel(key);
      const value = document.createElement('strong');
      value.textContent = valueOf(person, key);
      b.append(label, value);
      b.addEventListener('click', () => pick(valueOf(person, key)));
      box.append(b);
    }
  };
  draw();
  return box;
}

/** 배경 위의 판. ESC·바깥 클릭으로 닫고, 닫힐 때 onClose를 부른다. */
export function sheet(title: string, onClose: () => void): { box: HTMLElement; close(): void } {
  const backdrop = document.createElement('div');
  backdrop.className = 'dialog-backdrop';
  const box = document.createElement('div');
  box.className = 'dialog pdf-dialog';
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  box.setAttribute('aria-label', title);
  box.tabIndex = -1;
  const head = document.createElement('div');
  head.className = 'dialog-title';
  head.textContent = title;
  box.append(head);
  backdrop.append(box);
  document.body.append(backdrop);
  let open = true;
  const close = (): void => {
    if (!open) return;
    open = false;
    backdrop.remove();
    document.removeEventListener('keydown', onKey);
    onClose();
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') close();
  };
  document.addEventListener('keydown', onKey);
  backdrop.addEventListener('mousedown', (e) => {
    if (e.target === backdrop) close();
  });
  window.setTimeout(() => box.focus(), 0);
  return { box, close };
}

export const button = (label: string, run: () => void, primary = false): HTMLButtonElement => {
  const b = document.createElement('button');
  b.type = 'button';
  b.className = primary ? 'dw-btn primary' : 'dw-btn';
  b.textContent = label;
  b.addEventListener('click', run);
  return b;
};

/** 내 정보 고치기: 사람마다 칸을 적고 저장한다. */
export function openPeopleDialog(): void {
  const people = loadPeople(store);
  let current = people[0];
  const { box, close } = sheet(t('내 정보'), () => {});
  const note = document.createElement('div');
  note.className = 'dialog-message';
  note.textContent = t('이 컴퓨터에만 저장합니다');
  const who = document.createElement('div');
  who.className = 'pdf-tabs';
  const form = document.createElement('div');
  form.className = 'pdf-form';
  const draw = (): void => {
    who.replaceChildren(
      ...people.map((p) => {
        const b = button(personName(p), () => {
          current = p;
          draw();
        });
        b.setAttribute('aria-pressed', String(p === current));
        return b;
      }),
    );
    for (const relation of ['child', 'spouse', 'parent'] as const) {
      const add = button(`${relationLabel(relation)} ${t('더하기')}`, () => {
        current = { id: newPersonId(), relation, fields: {} };
        people.push(current);
        draw();
      });
      add.classList.add('pdf-add');
      who.append(add);
    }
    form.replaceChildren(
      ...keysOf(current).map((key) => {
        const label = document.createElement('label');
        const span = document.createElement('span');
        span.textContent = fieldLabel(key);
        const input = document.createElement('input');
        input.value = current.fields[key] ?? '';
        const person = current;
        input.addEventListener('input', () => {
          person.fields[key] = input.value;
        });
        label.append(span, input);
        return label;
      }),
    );
    if (current.relation !== 'me') {
      form.append(
        button(t('이 사람 지우기'), () => {
          people.splice(people.indexOf(current), 1);
          current = people[0];
          draw();
        }),
      );
    }
  };
  const row = document.createElement('div');
  row.className = 'dialog-buttons';
  row.append(
    button(t('저장'), () => {
      savePeople(store, people);
      close();
    }, true),
    button(t('취소'), close),
  );
  box.append(note, who, form, row);
  draw();
}

/** 문서의 역할(학생·보호자·신청인)에 맞는 사람을 고른다. */
function personFor(people: Person[], role: SlotRole): Person {
  const child = people.find((p) => p.relation === 'child');
  return role === 'student' && child ? child : people[0];
}

/** 알아본 칸과 넣을 값을 보여 주고, 확인하면 apply에 넘긴다. */
export function openFillDialog(slots: PdfFillSlot[], apply: (values: { fieldName: string; value: string }[]) => void): void {
  const people = loadPeople(store);
  const rows = slots.map((slot) => {
    const person = personFor(people, slot.role);
    return { slot, person, value: valueOf(person, slot.key) };
  }).filter((r) => r.value);
  if (!rows.length) {
    notice(slots.length ? t('채울 내 정보가 없습니다. 내 정보를 먼저 적어 주세요') : t('채울 수 있는 빈 칸을 찾지 못했습니다'));
    return;
  }
  const { box, close } = sheet(t('내 정보로 채우기'), () => {});
  const list = document.createElement('div');
  list.className = 'pdf-fill-list';
  const picks = rows.map((r) => {
    const label = document.createElement('label');
    const check = document.createElement('input');
    check.type = 'checkbox';
    check.checked = true;
    const what = document.createElement('span');
    what.textContent = r.slot.label;
    const value = document.createElement('strong');
    value.textContent = `${r.value} (${personName(r.person)})`;
    label.append(check, what, value);
    list.append(label);
    return { check, fieldName: r.slot.fieldName, value: r.value };
  });
  const buttons = document.createElement('div');
  buttons.className = 'dialog-buttons';
  buttons.append(
    button(t('넣기'), () => {
      close();
      apply(picks.filter((p) => p.check.checked).map(({ fieldName, value }) => ({ fieldName, value })));
    }, true),
    button(t('취소'), close),
  );
  box.append(list, buttons);
}
