// 한 번에 채우기 칸 찾기 엔진(fill-match.ts) 시험. 화면·실제 채우기는 headless E2E가 본다.
// 사용: cd apps/mobile && node --test fixtures/fill-match.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, '..');

// 엔진은 글자 폭을 호스트에 묻는다. make-fixtures.mjs와 같은 대략값(한글 1em, 그 밖 0.55em).
globalThis.measureTextWidth = (font, text) => {
  const px = Number(/(\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? 16);
  let w = 0;
  for (const ch of text) w += /[ᄀ-ᇿ㄰-㆏가-힯一-鿿□☑]/.test(ch) ? px : px * 0.55;
  return w;
};

const rh = await import(join(app, 'vendor/rhwp-core/rhwp.js'));
await rh.default({ module_or_path: readFileSync(join(app, 'vendor/rhwp-core/rhwp_bg.wasm')) });
const { findHwpSlots, findPdfSlots, labelKey, roleOf } = await import(join(app, 'src/fill-match.ts'));
const { pickFieldHint, hintLabelKey } = await import(join(app, 'src/fill-words.ts'));

// ── 시험용 문서 조립: [{ line: '글' } | { table: [[칸 글...], ...] }]을 적은 순서대로 얹는다 ──
const say = (label, r) => { const j = JSON.parse(r); if (j.ok === false) throw new Error(`${label}: ${r}`); return j; };

function buildDoc(steps) {
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  let p = 0;
  for (const s of steps) {
    if (s.line !== undefined) {
      say('insert', d.insertText(0, p, 0, s.line));
      say('split', d.splitParagraph(0, p, [...s.line].length));
      p += 1;
      continue;
    }
    const rows = s.table;
    const cols = rows[0].length;
    const t = say('table', d.createTable(0, p, 0, rows.length, cols));
    const tp = t.paraIdx ?? p;
    const ci = t.controlIdx ?? 0;
    rows.forEach((row, r) => row.forEach((text, c) => {
      if (text !== '') {
        const path = JSON.stringify([{ controlIndex: ci, cellIndex: r * cols + c, cellParaIndex: 0 }]);
        say('cell', d.insertTextInCellByPath(0, tp, path, 0, text));
      }
    }));
    p = tp + 1;
    // 표 뒤에 빈 문단이 있어야 다음 글을 이어 쓸 수 있다(make-fixtures.mjs와 같은 처치).
    if (p >= d.getParagraphCount(0)) say('split', d.splitParagraph(0, tp, 0));
  }
  return d;
}

// ── 합성 fixture: 체험학습 신청서(학생 표 + 보호자 표) ──
test('체험학습 신청서: 학생 5칸 + 보호자 3칸, 관계 줄은 아니다', () => {
  const doc = new rh.HwpDocument(readFileSync(join(app, 'fixtures/field-trip-form.hwp')));
  const slots = findHwpSlots(doc);
  assert.equal(slots.length, 8, JSON.stringify(slots));
  const at = (para, cell) => slots.find((s) => s.target.para === para && s.target.cell === cell);
  // 학생 표(문단 3): 표 위 "■ 학생 정보"가 역할을 정한다. 학교·학년은 아이 항목으로 맞춘다.
  const student = [
    [1, '성명', 'name'], [3, '생년월일', 'birth'], [5, '학교', 'school'],
    [7, '학년', 'grade'], [9, '반', 'klass'],
  ];
  for (const [cell, label, key] of student) {
    const s = at(3, cell);
    assert.ok(s, `학생 표 칸${cell}`);
    assert.equal(s.key, key);
    assert.equal(s.role, 'student');
    assert.equal(s.label, label);
    assert.equal(s.target.sec, 0);
    assert.equal(s.target.control, 0);
    assert.equal(s.page, 0); // 쪽 조회까지 붙는다
  }
  // 보호자 표(문단 5): "■ 보호자"가 역할을 정한다. 관계 줄은 라벨을 모르니 채우지 않는다.
  const guardian = [[1, '성명', 'name'], [5, '연락처', 'phone'], [7, '주소', 'address']];
  for (const [cell, label, key] of guardian) {
    const s = at(5, cell);
    assert.ok(s, `보호자 표 칸${cell}`);
    assert.equal(s.key, key);
    assert.equal(s.role, 'guardian');
    assert.equal(s.label, label);
  }
  assert.equal(at(5, 3), undefined, '관계 줄은 칸을 내지 않는다');
  // 같은 칸을 두 번 주지 않는다.
  const targets = new Set(slots.map((s) => `${s.target.sec}:${s.target.para}:${s.target.control}:${s.target.cell}`));
  assert.equal(targets.size, 8);
});

// ── 합성 fixture: 동의서(표 안에 역할 접두어 라벨과 미리 적힌 칸이 섞여 있다) ──
test('동의서: 학생 성명·생년월일만, 동의 여부 줄은 아니다', () => {
  const doc = new rh.HwpDocument(readFileSync(join(app, 'fixtures/consent-checkbox.hwp')));
  const slots = findHwpSlots(doc);
  assert.equal(slots.length, 2, JSON.stringify(slots));
  const [name, birth] = slots;
  assert.equal(name.target.para, 8);
  assert.equal(name.target.cell, 1);
  assert.equal(name.key, 'name');
  assert.equal(name.role, 'student'); // 라벨 "학생 성명"의 앞말
  assert.equal(birth.target.para, 8);
  assert.equal(birth.target.cell, 3);
  assert.equal(birth.key, 'birth');
  // 윗줄 라벨("학생 성명")의 역할을 이어 받는다 — 표 위 글에는 역할 말이 없어서다.
  // 이어 받기를 쓰지 않으면 null이 답이 되는데, 여기선 이어 받기를 골랐다(WORKER_REPORT.md 참고).
  assert.equal(birth.role, 'student');
  for (const s of slots) assert.notEqual(s.target.cell, 4); // 동의 여부 라벨 칸은 값이 아니다
  for (const s of slots) assert.notEqual(s.target.cell, 5); // □ 예 □ 아니요 칸도 아니다
});

// ── 짝짓기 규칙: 머리 행은 아래 칸이 값이다 ──
test('머리 행: 오른쪽이 또 라벨이면 바로 아래 칸이 값이다', () => {
  const doc = buildDoc([{ table: [['성명', '생년월일'], ['', '']] }]);
  const slots = findHwpSlots(doc);
  assert.equal(slots.length, 2, JSON.stringify(slots));
  assert.deepEqual(slots.map((s) => s.target.cell).sort(), [2, 3]);
  assert.equal(slots.find((s) => s.target.cell === 2)?.key, 'name');
  assert.equal(slots.find((s) => s.target.cell === 3)?.key, 'birth');
  // 역할 말이 어디에도 없으니 모른다.
  assert.equal(slots[0].role, null);
});

// ── 역할 규칙 ③: 같은 행의 역할 칸 ──
test('같은 행의 역할 칸: [학생 | 성명 | 빈칸]', () => {
  const doc = buildDoc([{ table: [['학생', '성명', '']] }]);
  const slots = findHwpSlots(doc);
  assert.equal(slots.length, 1, JSON.stringify(slots));
  assert.equal(slots[0].key, 'name');
  assert.equal(slots[0].role, 'student');
  assert.equal(slots[0].target.cell, 2);
});

// ── 역할 규칙 ②: 표 바로 위 제목 ──
test('표 위 제목: "■ 보호자" 다음 표는 보호자 역할이다', () => {
  const doc = buildDoc([{ line: '■ 보호자' }, { table: [['성명', ''], ['연락처', '']] }]);
  const slots = findHwpSlots(doc);
  assert.equal(slots.length, 2, JSON.stringify(slots));
  for (const s of slots) assert.equal(s.role, 'guardian');
});

// ── 이미 적힌 값이 있는 칸은 노린다 해도 빈 칸이 아니니 내지 않는다 ──
test('값이 이미 있는 칸은 칸 후보에서 뺀다', () => {
  const doc = buildDoc([{ table: [['성명', '김도어'], ['연락처', '']] }]);
  const slots = findHwpSlots(doc);
  assert.equal(slots.length, 1, JSON.stringify(slots));
  assert.equal(slots[0].key, 'phone');
});

// ── 막히면 빈 목록: 절대 던지지 않는다 ──
test('엔진이 막히면 빈 목록을 돌려준다', () => {
  const blank = rh.HwpDocument.createEmpty();
  blank.createBlankDocument();
  assert.deepEqual(findHwpSlots(blank), []);
  assert.deepEqual(findHwpSlots({}), []); // 엔진 API가 없는 객체
  assert.deepEqual(findHwpSlots(null), []); // 문서가 아니어도 던지지 않는다
});

// ── labelKey 단위 시험 ──
test('labelKey: 라벨 사전과 맞춘다', () => {
  const k = (l, c = true) => labelKey(l, c);
  assert.equal(k('성명'), 'name');
  assert.equal(k('성 명'), 'name'); // 띄어 쓴 라벨
  assert.equal(k('이름', false), 'name');
  assert.equal(k('성함', false), 'name');
  assert.equal(k('학생명'), 'name');
  assert.equal(k('아동명'), 'name');
  assert.equal(k('신청인', false), 'name');
  assert.equal(k('보호자명', false), 'name');
  assert.equal(k('학생 성명'), 'name'); // 역할 앞말을 떼고 맞춘다
  assert.equal(k('생년월일', false), 'birth');
  assert.equal(k('생일', false), 'birth');
  assert.equal(k('출생', false), 'birth');
  assert.equal(k('연락처', false), 'phone');
  assert.equal(k('비상연락처', false), 'phone');
  assert.equal(k('전화번호', false), 'phone'); // 번호가 아니다
  assert.equal(k('휴대전화', false), 'phone');
  assert.equal(k('이메일', false), 'email');
  assert.equal(k('전자우편', false), 'email');
  assert.equal(k('이메일주소', false), 'email'); // 주소가 아니다
  assert.equal(k('주소', false), 'address');
  assert.equal(k('거주지', false), 'address');
  assert.equal(k('학교'), 'school');
  assert.equal(k('학교', false), 'org'); // 어름이면 소속으로
  assert.equal(k('학교명', false), 'org');
  assert.equal(k('학 년'), 'grade'); // 띄어 쓴 라벨
  assert.equal(k('학년', false), 'title');
  assert.equal(k('반'), 'klass');
  assert.equal(k('반', false), 'klass');
  assert.equal(k('학년반'), null); // 겹친 학년/반은 아직 맞추지 않는다
  assert.equal(k('학년/반'), null);
  assert.equal(k('출석번호'), 'number');
  assert.equal(k('번호'), 'number');
  assert.equal(k('소속', false), 'org');
  assert.equal(k('회사', false), 'org');
  assert.equal(k('직장', false), 'org');
  assert.equal(k('직위', false), 'title');
  assert.equal(k('직급', false), 'title');
  assert.equal(k('직책', false), 'title');
  assert.equal(k('보호자 연락처', false), 'phone');
  assert.equal(k('신청인 연락처', false), 'phone'); // 신청인(이름)이 아니라 연락처
  // 채우지 않을 것들
  assert.equal(k('관계'), null);
  assert.equal(k('비고'), null);
  assert.equal(k('서명'), null); // 성명과 글자가 다르다
  assert.equal(k('날짜'), null);
  assert.equal(k('기간'), null);
  assert.equal(k('목적'), null);
  assert.equal(k('주민등록번호'), null); // 저장하지 않는 항목
  assert.equal(k('계좌번호'), null);
  assert.equal(k('학년도'), null); // 학년과 글자가 겹치는 말
  assert.equal(k('동의 여부'), null);
  assert.equal(k(''), null);
});

// ── 다국어 라벨: 언어마다 2개 이상 ──
test('labelKey: 다국어 라벨을 항목에 맞춘다', () => {
  const cases = [
    // [라벨, 아이 여부, 기대 항목]
    ['Date of birth:', false, 'birth'], ['Birthday', false, 'birth'],
    ['Full name', false, 'name'], ['Phone number', false, 'phone'],
    ['Fecha de nacimiento', false, 'birth'], ['Teléfono', false, 'phone'],
    ['Nombre completo', false, 'name'], ['Dirección', false, 'address'],
    ['Date de naissance', false, 'birth'], ['Nom complet', false, 'name'],
    ['Téléphone', false, 'phone'], ['Adresse', false, 'address'],
    ['Data de nascimento', false, 'birth'], ['Celular', false, 'phone'],
    ['Nome completo', false, 'name'], ['Escola', true, 'school'],
    ['Geburtsdatum', false, 'birth'], ['Handy', false, 'phone'],
    ['Name des Kindes', false, 'name'], ['Schule', true, 'school'],
    ['氏名', false, 'name'], ['生年月日', false, 'birth'],
    ['お名前', false, 'name'], ['電話番号', false, 'phone'],
    ['出生日期', false, 'birth'], ['手机', false, 'phone'],
    ['姓名', false, 'name'], ['地址', false, 'address'],
    ['出生年月日', false, 'birth'], ['電子郵件', false, 'email'],
    ['學校', true, 'school'], ['學號', true, 'number'],
    ['Họ và tên', false, 'name'], ['Ngày sinh', false, 'birth'],
    ['Số điện thoại', false, 'phone'], ['Địa chỉ', false, 'address'],
    ['Parent’s name', false, 'name'], ['Company name', false, 'org'],
    ['School name', true, 'school'], ['School name', false, 'org'],
    ['School', true, 'school'], ['Grade', true, 'grade'], ['Grade', false, 'title'],
    ['Student number', true, 'number'], ['No.', true, 'number'],
  ];
  for (const [label, child, want] of cases) {
    assert.equal(labelKey(label, child), want, label);
  }
});

// ── 다국어 거부: 나누어진 성·아이디·서명 따위는 맞추지 않는다 ──
test('labelKey: 거부 말을 맞추지 않는다', () => {
  for (const label of [
    'Username', 'Last name', 'First name', 'Surname', 'Given name', 'Family name',
    'Apellido', 'Prénom', 'Nom de famille', 'Sobrenome', 'Nachname', 'Vorname',
    'Passport No.', 'IBAN', 'SSN', 'Account', 'Signature',
  ]) {
    assert.equal(labelKey(label, false), null, label);
    assert.equal(labelKey(label, true), null, label);
  }
  // "Hotel phone"은 Hotel 속의 tel이 아니라 phone 말로 맞춘다.
  assert.equal(labelKey('Hotel phone', false), 'phone');
  // "Nom et prénom"(전체 이름)은 거부보다 이름 말이 앞서 이긴다.
  assert.equal(labelKey('Nom et prénom', false), 'name');
  assert.equal(labelKey('Vor- und Nachname', false), 'name');
});

// ── 다국어 역할 ──
test('roleOf: 다국어 역할 말을 본다', () => {
  assert.equal(roleOf("Parent's name"), 'guardian');
  assert.equal(roleOf('Student name'), 'student');
  assert.equal(roleOf('Fecha de nacimiento del alumno'), 'student');
  assert.equal(roleOf('■ 保護者'), 'guardian');
  assert.equal(roleOf('Họ và tên của con'), 'student');
  assert.equal(roleOf('Tutorial'), null); // tutor와는 다른 말이다
  assert.equal(roleOf('Contact'), null); // Con(베트남어 아이)과는 다른 말이다
});

// ── 칩 힌트: 예전 \b 결함("Date of birth"를 못 찾던 일) ──
test('pickFieldHint: 영어 라벨도 찾는다', () => {
  assert.equal(pickFieldHint(['Date of birth']), 'Date of birth');
  assert.equal(pickFieldHint(['관계', null]), null);
  assert.equal(pickFieldHint(['전화번호']), '전화번호');
});

// ── PDF 양식 칸 찾기 ──
test('findPdfSlots: 칸 이름만으로 맞춘다', () => {
  const slots = findPdfSlots([
    { name: 'student_name', page: 0, kind: 'text', empty: true },
    { name: 'dob', page: 0, kind: 'text', empty: true },
    { name: 'parentPhone', page: 1, kind: 'text', empty: true },
  ]);
  assert.equal(slots.length, 3);
  const byName = Object.fromEntries(slots.map((s) => [s.fieldName, s]));
  assert.equal(byName.student_name.key, 'name');
  assert.equal(byName.student_name.role, 'student');
  assert.equal(byName.dob.key, 'birth');
  assert.equal(byName.dob.role, null);
  assert.equal(byName.parentPhone.key, 'phone');
  assert.equal(byName.parentPhone.role, 'guardian');
  assert.equal(byName.parentPhone.page, 1);
});

test('findPdfSlots: 보조 이름 우선, 값이 있거나 글자 칸이 아니면 뺀다', () => {
  const slots = findPdfSlots([
    // 보조 이름이 이긴다: 칸 이름은 엉뚱해도 alt가 생년월일이면 birth.
    { name: 'field1', alt: 'Date of birth', left: 'Name', page: 0, kind: 'text', empty: true },
    // 값이 있으면 뺀다.
    { name: 'student_name', page: 0, kind: 'text', empty: false },
    // 체크 칸은 뺀다.
    { name: 'agree', alt: 'Agree', page: 0, kind: 'other', empty: true },
    // 위쪽 제목으로 역할을 본다.
    { name: 'name', left: 'Name', above: '■ 학생 정보', page: 2, kind: 'text', empty: true },
  ]);
  assert.equal(slots.length, 2, JSON.stringify(slots));
  assert.equal(slots[0].key, 'birth');
  assert.equal(slots[0].label, 'Date of birth');
  assert.equal(slots[1].key, 'name');
  assert.equal(slots[1].role, 'student');
  assert.equal(slots[1].page, 2);
});

test('findPdfSlots: 막히면 빈 목록을 돌려준다', () => {
  assert.deepEqual(findPdfSlots([]), []);
  assert.deepEqual(findPdfSlots(null), []);
  assert.deepEqual(findPdfSlots([{ name: 'x', page: 0, kind: 'text', empty: true }]), []);
});

// ── roleOf 단위 시험 ──
test('roleOf: 맥락 말로 역할을 본다', () => {
  assert.equal(roleOf('학생 성명'), 'student');
  assert.equal(roleOf('■ 학생 정보'), 'student');
  assert.equal(roleOf('아동명'), 'student');
  assert.equal(roleOf('자녀 인적사항'), 'student');
  assert.equal(roleOf('2. 보호자'), 'guardian');
  assert.equal(roleOf('보호자 연락처'), 'guardian');
  assert.equal(roleOf('학부모 성명'), 'guardian');
  assert.equal(roleOf('법정대리인'), 'guardian');
  assert.equal(roleOf('부모 인적사항'), 'guardian');
  assert.equal(roleOf('신청인'), 'applicant');
  assert.equal(roleOf('신청자 주소'), 'applicant');
  assert.equal(roleOf('본인 확인'), 'applicant');
  assert.equal(roleOf('성명'), null);
  assert.equal(roleOf('위와 같이 신청합니다'), null); // 신청인과는 다른 말이다
  assert.equal(roleOf(''), null);
});

test('칩 전용 힌트 말은 한 번에 채우기에 쓰이지 않는다', () => {
  assert.equal(labelKey('Year of birth', false), 'birth');
  assert.equal(labelKey("Mother's maiden name", false), null);
  assert.equal(labelKey('담당자', false), null); // 받는 쪽 칸일 수 있어 자동 채우기 안 함
  assert.equal(hintLabelKey('담당자', false), 'name');
  assert.equal(hintLabelKey('학과', false), 'org');
  assert.equal(pickFieldHint(['작성자']), '작성자');
});
