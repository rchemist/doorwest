// 사람 목록 저장: 네모 칸 하나(get/set)만 주입받는 순수 로직. DOM을 모르므로
// Node 테스트에서는 Map으로 갈아 끼운다(app.js에서는 localStorage를 넣는다).
// 항목 이름·관계는 people-types.ts 하나를 가족 프로필·한 번에 채우기가 같이 본다.
import { FIELD_LABEL, RELATION_LABEL } from './people-types.ts';
import type { FieldKey, Person, Relation } from './people-types.ts';

/** localStorage와 같은 꼴의 저장 칸. 사람 목록은 이것만 알면 읽고 쓸 수 있다. */
export type KVStore = { get(k: string): string | null; set(k: string, v: string): void };

const KEY_V2 = 'dw.myinfo.v2'; // { people: Person[] }
const KEY_V1 = 'dw.myinfo.v1'; // 옛 한 사람 내 정보. 옮겨 두고도 지우지 않는다.
const KEY_DOC = 'dw.myinfo.docPerson'; // { docId: personId }
const DOC_CAP = 200; // 문서별 마지막 사람은 200문서까지만 기억하고, 넘치면 가장 오래 된 것부터 버린다.

// 저장해도 되는 항목만. 주민등록번호·계좌번호는 FieldKey가 아니므로 애초에 저장될 수 없다.
const FIELD_KEYS = Object.keys(FIELD_LABEL) as FieldKey[];
const RELATIONS: Relation[] = ['me', 'child', 'spouse', 'parent', 'other'];

const isFieldKey = (k: string): k is FieldKey => (FIELD_KEYS as string[]).includes(k);

// 저장값을 사람 모양으로 다듬는다. 모르는 항목·글자가 아닌 값은 조용히 버린다.
function sanitizePerson(raw: unknown): Person | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const r = raw as Record<string, unknown>;
  if (typeof r.id !== 'string' || !r.id) return null;
  const relation: Relation = RELATIONS.includes(r.relation as Relation)
    ? (r.relation as Relation)
    : r.id === 'me' ? 'me' : 'other';
  const fields: Person['fields'] = {};
  if (r.fields && typeof r.fields === 'object' && !Array.isArray(r.fields)) {
    for (const [k, v] of Object.entries(r.fields as Record<string, unknown>)) {
      if (isFieldKey(k) && typeof v === 'string') {
        const t = v.trim();
        if (t) fields[k] = t; // 빈 글자는 저장하지 않은 것과 같다.
      }
    }
  }
  return { id: r.id, relation, fields };
}

// 옛 형식(v1: 한 사람 내 정보)을 '나' 사람으로 옮겨 본다. 원본 v1은 그대로 둔다.
function meFromV1(store: KVStore): Person | null {
  let raw: unknown = null;
  try { raw = JSON.parse(store.get(KEY_V1) ?? 'null'); } catch { raw = null; }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const me = sanitizePerson({ id: 'me', relation: 'me', fields: raw });
  return me && Object.keys(me.fields).length ? me : null;
}

/** 사람 목록을 읽는다. '나'(id 'me')는 늘 맨 앞에 있고, 없으면 빈 '나'를 만든다.
 *  v2가 아직 없고 v1이 있으면 v1을 '나'로 옮겨 보여 준다(저장은 다음 savePeople 때). */
export function loadPeople(store: KVStore): Person[] {
  const out: Person[] = [];
  const seen = new Set<string>();
  let raw: unknown = null;
  try { raw = JSON.parse(store.get(KEY_V2) ?? 'null'); } catch { raw = null; }
  const list = raw && typeof raw === 'object' && !Array.isArray(raw)
    && Array.isArray((raw as { people?: unknown }).people)
    ? (raw as { people: unknown[] }).people
    : null;
  if (list) {
    for (const item of list) {
      const p = sanitizePerson(item);
      if (p && !seen.has(p.id)) { seen.add(p.id); out.push(p); }
    }
  } else {
    const me = meFromV1(store);
    if (me) out.push(me);
  }
  const meIdx = out.findIndex((p) => p.id === 'me');
  if (meIdx < 0) out.unshift({ id: 'me', relation: 'me', fields: {} });
  else if (meIdx > 0) out.unshift(...out.splice(meIdx, 1)); // '나'를 맨 앞으로.
  return out;
}

/** 사람 목록을 쓴다. 저장 전에 같은 다듬기를 거치므로 금지 항목은 여기서도 걸러진다. */
export function savePeople(store: KVStore, people: Person[]): void {
  const out: Person[] = [];
  const seen = new Set<string>();
  for (const p of people) {
    const s = sanitizePerson(p);
    if (s && !seen.has(s.id)) { seen.add(s.id); out.push(s); }
  }
  store.set(KEY_V2, JSON.stringify({ people: out }));
}

/** 사용자가 '나'의 정보를 지웠을 때 옛 v1 사본도 비운다(v2가 있으면 v1은 다시 읽히지 않는다). */
export function purgeLegacyMyInfo(store: KVStore): void {
  if (store.get(KEY_V1) !== null) store.set(KEY_V1, '');
}

/** 칩·목록에 붙을 이름. '나', '아이 · 김하늘', 이름이 없으면 '아이'만. */
export function personTitle(p: Person): string {
  if (p.relation === 'me') return '나';
  const label = RELATION_LABEL[p.relation] ?? RELATION_LABEL.other;
  const name = (p.fields.name ?? '').trim();
  return name ? `${label} · ${name}` : label;
}

/** 새 사람의 짧은 무작위 글자 id('me'와 겹치지 않게 p로 시작한다). */
export function newPersonId(): string {
  let s = Math.random().toString(36).slice(2);
  while (s.length < 8) s += Math.random().toString(36).slice(2);
  return `p${s.slice(0, 8)}`;
}

function readDocMap(store: KVStore): Record<string, string> {
  let raw: unknown = null;
  try { raw = JSON.parse(store.get(KEY_DOC) ?? '{}'); } catch { raw = null; }
  const out: Record<string, string> = {};
  if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
    for (const [k, v] of Object.entries(raw)) if (typeof v === 'string' && v) out[k] = v;
  }
  return out;
}

/** 이 문서에서 마지막으로 쓴 사람. 기억이 없으면 '나'. 문서가 없을 때는 빈 문서 자리('')를 쓴다. */
export function docPerson(store: KVStore, docId: string | null): string {
  return readDocMap(store)[docId ?? ''] ?? 'me';
}

/** 이 문서에 마지막으로 쓴 사람을 적는다. 200문서를 넘기면 가장 오래 된 것부터 버린다. */
export function setDocPerson(store: KVStore, docId: string | null, personId: string): void {
  if (!personId) return;
  const map = readDocMap(store);
  const key = docId ?? '';
  delete map[key]; // 이미 있던 문서는 지우고 다시 넣어 맨 뒤(가장 최근)로 간다.
  const keys = Object.keys(map);
  while (keys.length >= DOC_CAP) delete map[keys.shift()!];
  map[key] = personId;
  store.set(KEY_DOC, JSON.stringify(map));
}
