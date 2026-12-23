// 가족 프로필 중 순수 저장 로직(people-store.ts)의 시험. 시트·칩은 화면이 맡는다.
// 실행: apps/mobile 에서 `node --test fixtures/people.test.mjs`
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { purgeLegacyMyInfo, loadPeople, savePeople, personTitle, newPersonId, docPerson, setDocPerson } from '../src/people-store.ts';

// localStorage 대신 쓸 Map 저장 칸. people-store는 get/set만 알면 된다.
const mem = (init = {}) => {
  const m = new Map(Object.entries(init));
  return { get: (k) => m.get(k) ?? null, set: (k, v) => void m.set(k, v), map: m };
};

const V1 = {
  name: '김도어', birth: '1980-01-01', phone: '010-1234-5678', email: 'me@example.com',
  address: '서울특별시 중구 세종대로 110', org: '도어대학교', title: '부장',
};

// — v1 → v2 옮기기 —

test('v1만 있으면 7개 값을 모두 "나"로 옮겨 보여 준다', () => {
  const s = mem({ 'dw.myinfo.v1': JSON.stringify(V1) });
  const ppl = loadPeople(s);
  assert.equal(ppl.length, 1);
  assert.equal(ppl[0].id, 'me');
  for (const [k, v] of Object.entries(V1)) assert.equal(ppl[0].fields[k], v, k);
});

test('옮겨도 v1 원본은 그대로 둔다', () => {
  const raw = JSON.stringify(V1);
  const s = mem({ 'dw.myinfo.v1': raw });
  loadPeople(s);
  assert.equal(s.map.get('dw.myinfo.v1'), raw);
  savePeople(s, loadPeople(s));
  assert.equal(s.map.get('dw.myinfo.v1'), raw); // 저장한 뒤에도.
  assert.ok(s.map.get('dw.myinfo.v2').includes('김도어')); // 대신 v2가 생긴다.
});

test('purgeLegacyMyInfo: 지우면 v1 사본이 비고 나는 다시 옛 값으로 살아나지 않는다', () => {
  const s = mem({ 'dw.myinfo.v1': JSON.stringify(V1) });
  savePeople(s, loadPeople(s).map((p) => ({ ...p, fields: {} })));
  purgeLegacyMyInfo(s);
  assert.equal(s.map.get('dw.myinfo.v1'), '');
  assert.ok(!JSON.stringify([...s.map.values()]).includes('김도어'));
  assert.deepEqual(loadPeople(s)[0].fields, {});
});

test('v2가 이미 있으면 v1을 다시 옮기지 않는다', () => {
  const s = mem({
    'dw.myinfo.v1': JSON.stringify(V1),
    'dw.myinfo.v2': JSON.stringify({ people: [{ id: 'me', relation: 'me', fields: { name: '새이름' } }] }),
  });
  const ppl = loadPeople(s);
  assert.equal(ppl[0].fields.name, '새이름');
  assert.equal(ppl.length, 1);
});

// — '나'는 늘 맨 앞 —

test('빈 저장에서도 나 한 명은 있다', () => {
  const ppl = loadPeople(mem());
  assert.deepEqual(ppl.map((p) => p.id), ['me']);
  assert.equal(ppl[0].relation, 'me');
});

test('나가 중간에 저장돼 있어도 맨 앞으로 온다', () => {
  const s = mem({ 'dw.myinfo.v2': JSON.stringify({ people: [
    { id: 'p1', relation: 'child', fields: { name: '김하늘' } },
    { id: 'me', relation: 'me', fields: { name: '김도어' } },
    { id: 'p2', relation: 'spouse', fields: {} },
  ] }) });
  assert.deepEqual(loadPeople(s).map((p) => p.id), ['me', 'p1', 'p2']);
});

test('나가 없으면 빈 나를 맨 앞에 보태고 나머지 순서는 그대로다', () => {
  const s = mem({ 'dw.myinfo.v2': JSON.stringify({ people: [
    { id: 'p1', relation: 'child', fields: { name: '김하늘' } },
    { id: 'p2', relation: 'parent', fields: {} },
  ] }) });
  assert.deepEqual(loadPeople(s).map((p) => p.id), ['me', 'p1', 'p2']);
});

// — 깨진 값·모르는 항목 —

test('깨진 JSON이면 나 한 명으로 무사히 돌아온다', () => {
  for (const bad of ['{oops', '"글자"', '[]', '{"people": "아니야"}', '123']) {
    const ppl = loadPeople(mem({ 'dw.myinfo.v2': bad }));
    assert.deepEqual(ppl.map((p) => p.id), ['me'], bad);
  }
});

test('금지 항목(rrn 따위)과 모르는 항목은 조용히 버린다', () => {
  const s = mem({ 'dw.myinfo.v2': JSON.stringify({ people: [
    { id: 'me', relation: 'me', fields: { name: '김도어', rrn: '900101-1234568', account: '123-456', foo: 'x' } },
    { id: 'p1', relation: 'child', fields: { school: '도어초등학교', grade: 3, klass: null, junk: 'y' } },
  ] }) });
  const [me, kid] = loadPeople(s);
  assert.deepEqual(Object.keys(me.fields), ['name']);
  assert.deepEqual(Object.keys(kid.fields), ['school']);
});

test('id가 없는 사람과 겹치는 id는 버린다', () => {
  const s = mem({ 'dw.myinfo.v2': JSON.stringify({ people: [
    { relation: 'child', fields: { name: '몰라' } },
    { id: 'p1', relation: 'child', fields: { name: '김하늘' } },
    { id: 'p1', relation: 'child', fields: { name: '또하늘' } },
  ] }) });
  const ppl = loadPeople(s);
  assert.deepEqual(ppl.map((p) => p.id), ['me', 'p1']);
  assert.equal(ppl[1].fields.name, '김하늘');
});

test('모르는 관계는 기타로, 나는 나로 둔다', () => {
  const s = mem({ 'dw.myinfo.v2': JSON.stringify({ people: [
    { id: 'p1', relation: '친구', fields: {} },
    { id: 'p2', fields: {} },
  ] }) });
  const [, p1, p2] = loadPeople(s);
  assert.equal(p1.relation, 'other');
  assert.equal(p2.relation, 'other');
});

test('저장할 때도 같은 다듬기를 거친다', () => {
  const s = mem();
  savePeople(s, [{ id: 'me', relation: 'me', fields: { name: '  김도어  ', rrn: '위험' } }, '이상한 값']);
  const ppl = loadPeople(s);
  assert.deepEqual(ppl.map((p) => p.id), ['me']);
  assert.equal(ppl[0].fields.name, '김도어');
  assert.ok(!JSON.stringify(s.map.get('dw.myinfo.v2')).includes('위험'));
});

// — 문서별 사람 —

test('docPerson은 기본이 나다', () => {
  const s = mem();
  assert.equal(docPerson(s, 'doc1'), 'me');
  assert.equal(docPerson(s, null), 'me');
});

test('setDocPerson으로 적고 다시 읽는다. 문서가 없을 때는 따로 적힌다', () => {
  const s = mem();
  setDocPerson(s, 'doc1', 'p1');
  assert.equal(docPerson(s, 'doc1'), 'p1');
  assert.equal(docPerson(s, 'doc2'), 'me');
  setDocPerson(s, null, 'p2');
  assert.equal(docPerson(s, null), 'p2');
  assert.equal(docPerson(s, 'doc1'), 'p1'); // 빈 문서 자리와 섞이지 않는다.
});

test('빈 사람 id는 적지 않는다', () => {
  const s = mem();
  setDocPerson(s, 'doc1', '');
  assert.equal(docPerson(s, 'doc1'), 'me');
});

test('200문서까지만 기억하고 가장 오래 된 것부터 버린다', () => {
  const s = mem();
  for (let i = 0; i < 200; i++) setDocPerson(s, `doc${i}`, 'p1');
  const map = JSON.parse(s.map.get('dw.myinfo.docPerson'));
  assert.equal(Object.keys(map).length, 200);
  assert.equal(docPerson(s, 'doc0'), 'p1');
  setDocPerson(s, 'doc200', 'p2'); // 201번째: doc0가 밀린다.
  assert.equal(docPerson(s, 'doc0'), 'me');
  assert.equal(docPerson(s, 'doc1'), 'p1');
  assert.equal(docPerson(s, 'doc200'), 'p2');
  assert.equal(Object.keys(JSON.parse(s.map.get('dw.myinfo.docPerson'))).length, 200);
  setDocPerson(s, 'doc1', 'p2'); // 다시 적은 문서는 가장 최근이 된다.
  setDocPerson(s, 'doc201', 'p1');
  assert.equal(docPerson(s, 'doc1'), 'p2');
  assert.equal(docPerson(s, 'doc2'), 'me'); // doc2가 이제 가장 오래 됐다.
});

test('docPerson이 깨졌으면 기본으로 돌아온다', () => {
  assert.equal(docPerson(mem({ 'dw.myinfo.docPerson': '{oops' }), 'doc1'), 'me');
});

// — 사람 이름 —

test('personTitle: 나는 나', () => {
  assert.equal(personTitle({ id: 'me', relation: 'me', fields: { name: '김도어' } }), '나');
});

test('personTitle: 관계와 이름을 붙인다', () => {
  assert.equal(personTitle({ id: 'p1', relation: 'child', fields: { name: '김하늘' } }), '아이 · 김하늘');
  assert.equal(personTitle({ id: 'p2', relation: 'spouse', fields: { name: '이도어' } }), '배우자 · 이도어');
});

test('personTitle: 이름이 없으면 관계만', () => {
  assert.equal(personTitle({ id: 'p1', relation: 'child', fields: {} }), '아이');
  assert.equal(personTitle({ id: 'p2', relation: 'other', fields: { school: '도어고' } }), '기타');
});

// — 새 사람 id —

test('newPersonId는 p로 시작하고 겹치지 않는다', () => {
  const ids = new Set(Array.from({ length: 200 }, () => newPersonId()));
  assert.equal(ids.size, 200);
  for (const id of ids) {
    assert.match(id, /^p[0-9a-z]+$/);
    assert.ok(id.length >= 7);
    assert.notEqual(id, 'me');
  }
});
