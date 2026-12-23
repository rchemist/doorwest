// 영어 견본 문서 만들기: apps/mobile/src/samples/sample-form-en.pdf (합성 문서).
// 사용: cd apps/mobile && node fixtures/make-sample-en.mjs
// A4 한 쪽 "Field Trip Permission Form" — 한국어 견본(sample-form.pdf)과 같은 쓰임:
// 안내 글 + 제출 기한 문장 + AcroForm 글자 칸 8개 + 체크 칸 1개 + 서명·날짜 줄.
// 실제 사람·학교·연락처를 쓰지 않는다(전화 555-0100, 메일 example.com).
// 다시 돌려도 바이트가 같게 생성일 메타데이터를 고정한다.
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, '..');
const out = join(app, 'src/samples/sample-form-en.pdf');

const { PDFDocument, StandardFonts, rgb } = await import('pdf-lib');

const pdf = await PDFDocument.create();
const fixed = new Date('2026-01-01T00:00:00Z');
pdf.setCreationDate(fixed);
pdf.setModificationDate(fixed);

const font = await pdf.embedFont(StandardFonts.Helvetica);
const page = pdf.addPage([595.28, 841.89]); // A4
const form = pdf.getForm();

page.drawText('Field Trip Permission Form', { x: 60, y: 786, size: 20, font });
page.drawText('Westbrook Elementary School', { x: 60, y: 760, size: 13, font });
page.drawText('Our class will visit the city science museum on December 18, 2026.', { x: 60, y: 732, size: 11, font });
page.drawText('Students travel by school bus with their teachers.', { x: 60, y: 716, size: 11, font });
page.drawText('Please return this form by December 12, 2026.', { x: 60, y: 690, size: 11, font });
page.drawText('Questions? Call 555-0100 or write to hello@example.com.', { x: 60, y: 664, size: 11, font });

// 라벨(그림 글) + AcroForm 글자 칸. 한국어 견본과 같은 쓰임의 영어 칸이다.
const rows = [
  ['Student name:', 'student_name'],
  ['Grade:', 'grade'],
  ['Class:', 'class'],
  ['Date of birth:', 'date_of_birth'],
  ['Parent/Guardian name:', 'parent_guardian_name'],
  ['Phone:', 'phone'],
  ['Email:', 'email'],
  ['Address:', 'address'],
];
let y = 622;
for (const [label, name] of rows) {
  page.drawText(label, { x: 60, y, size: 11, font });
  const tf = form.createTextField(name);
  tf.addToPage(page, { x: 220, y: y - 5, width: 315, height: 20, borderWidth: 1, borderColor: rgb(0, 0, 0) });
  y -= 32;
}

// 체크 칸 하나.
page.drawText('I agree to the trip.', { x: 60, y, size: 11, font });
const agree = form.createCheckBox('agree');
agree.addToPage(page, { x: 220, y: y - 4, width: 14, height: 14, borderWidth: 1, borderColor: rgb(0, 0, 0) });

// 서명·날짜 줄(그림 글 — 서명 자리 찾기가 쓰는 표지).
y -= 40;
page.drawText('Parent Signature: ________', { x: 60, y, size: 11, font });
y -= 28;
page.drawText('Date: ________', { x: 60, y, size: 11, font });

form.updateFieldAppearances(font);
writeFileSync(out, await pdf.save());
console.log('ok', out);
