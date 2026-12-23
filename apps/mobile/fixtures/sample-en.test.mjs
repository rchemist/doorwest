// 영어 견본 문서(sample-form-en.pdf) 시험. 화면 열기는 headless E2E가 본다.
// 사용: cd apps/mobile && node --test fixtures/sample-en.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { inflateSync } from 'node:zlib';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, '..');

const { PDFDocument } = await import('pdf-lib');
const { findPdfSlots } = await import(join(app, 'src/fill-match.ts'));
const { findSpotRanges } = await import(join(app, 'src/sign-spots-text.ts'));
const { findDeadlines } = await import(join(app, 'src/deadline-find.ts'));

const bytes = readFileSync(join(app, 'src/samples/sample-form-en.pdf'));
const pdf = await PDFDocument.load(bytes);
const form = pdf.getForm();

// 글자 칸 8개 + 체크 칸 1개.
const TEXT_NAMES = [
  'student_name', 'grade', 'class', 'date_of_birth',
  'parent_guardian_name', 'phone', 'email', 'address',
];

test('영어 견본: 글자 칸 이름 목록이 기대와 같다', () => {
  const texts = form.getFields()
    .filter((f) => f.constructor.name === 'PDFTextField')
    .map((f) => f.getName());
  assert.deepEqual(texts, TEXT_NAMES);
  assert.equal(form.getCheckBox('agree').getName(), 'agree');
});

test('영어 견본: 칸 이름만으로 이름·생년월일·전화·이메일·주소를 찾는다', () => {
  const slots = findPdfSlots(TEXT_NAMES.map((name) => ({ name, page: 0, kind: 'text', empty: true })));
  const byName = Object.fromEntries(slots.map((s) => [s.fieldName, s]));
  assert.equal(byName.student_name.key, 'name');
  assert.equal(byName.student_name.role, 'student');
  assert.equal(byName.date_of_birth.key, 'birth');
  assert.equal(byName.parent_guardian_name.key, 'name');
  assert.equal(byName.parent_guardian_name.role, 'guardian');
  assert.equal(byName.phone.key, 'phone');
  assert.equal(byName.email.key, 'email');
  assert.equal(byName.address.key, 'address');
});

test('영어 견본: "Parent Signature: ________"에서 서명 자리를 찾는다', () => {
  const line = 'Parent Signature: ________';
  const ranges = findSpotRanges(line);
  assert.equal(ranges.length, 1);
  assert.equal(line.slice(ranges[0].start, ranges[0].end), 'Signature:');
});

// 그림 글은 Flate 압축 스트림에 16진으로 들어 있다. 풀고 공백을 걷어 16진으로 맞춘다.
const toHex = (s) => Buffer.from(s, 'latin1').toString('hex').toUpperCase();
function pdfHex(pdfBytes) {
  const raw = Buffer.from(pdfBytes).toString('latin1');
  let streams = '';
  for (const m of raw.matchAll(/stream\r?\n([\s\S]*?)endstream/g)) {
    try {
      streams += inflateSync(Buffer.from(m[1], 'latin1')).toString('latin1');
    } catch { /* Flate가 아닌 스트림은 건너뛴다 */ }
  }
  return streams.replace(/\s+/g, '').toUpperCase();
}
const pageHex = pdfHex(bytes);

test('영어 견본: 안내·기한·연락처·동의·서명 줄이 그림 글로 들어 있다', () => {
  for (const s of [
    'Field Trip Permission Form',
    'Westbrook Elementary School',
    'Please return this form by December 12, 2026.',
    'Questions? Call 555-0100 or write to hello@example.com.',
    'I agree to the trip.',
    'Parent Signature: ________',
    'Date: ________',
  ]) {
    assert.ok(pageHex.includes(toHex(s)), s);
  }
});

test('영어 견본: 기한 문장에서 2026-12-12를 찾는다', () => {
  const sentence = 'Please return this form by December 12, 2026.';
  const today = { y: 2026, m: 11, d: 24 };
  assert.deepEqual(findDeadlines(sentence, today).map((f) => f.iso), ['2026-12-12']);
});
