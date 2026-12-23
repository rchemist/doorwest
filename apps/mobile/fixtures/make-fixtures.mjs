// 합성 시험 문서 만들기(실제 서류 아님). 고치기 도구(표시·글자) 확인용.
//   node apps/mobile/fixtures/make-fixtures.mjs
// 만드는 것: consent-checkbox.hwp(□ 동의 칸이 있는 표 신청서), consent-nofield.pdf(입력 칸 없는 동의서),
//   sign-form.hwp((인)·서명: 자리가 있는 신청서), field-trip-form.hwp(학생 표 5칸·보호자 표 3칸 — 한 번에 채우기 확인용),
//   resume-form.hwp("사진" 칸이 있는 이력서 — 사진 도구), pii-form.docx(주민·계좌 번호 — 보내기 전 점검 Office),
//   photo-stamp-form.hwpx(사진 칸·학생 표·보호자 표·(인)·주민등록번호 줄이 있는 신청서)
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const app = join(here, '..');

// 엔진은 글자 폭을 호스트에 묻는다. 시험 문서 생성에는 대략값이면 된다(한글 1em, 그 밖 0.55em).
globalThis.measureTextWidth = (font, text) => {
  const px = Number(/(\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? 16);
  let w = 0;
  for (const ch of text) w += /[ᄀ-ᇿ㄰-㆏가-힯一-鿿□☑]/.test(ch) ? px : px * 0.55;
  return w;
};

const rh = await import(join(app, 'vendor/rhwp-core/rhwp.js'));
await rh.default({ module_or_path: readFileSync(join(app, 'vendor/rhwp-core/rhwp_bg.wasm')) });
const doc = rh.HwpDocument.createEmpty();
doc.createBlankDocument();

const say = (label, r) => { const j = JSON.parse(r); if (j.ok === false) throw new Error(`${label}: ${r}`); return j; };
let para = 0;
const line = (text) => {
  say('insert', doc.insertText(0, para, 0, text));
  say('split', doc.splitParagraph(0, para, [...text].length));
  para += 1;
};
line('교외체험학습 신청서 (합성 시험 문서)');
line('');
line('학생 성명:            학년/반:');
line('보호자 성명:              (인)');
line('');
line('개인정보 수집·이용에 동의합니까?   □ 동의함   □ 동의하지 않음');
line('체험학습 형태:   □ 가족 동반 여행   □ 친인척 방문   □ 기타');
line('');
// 표: 라벨 칸과 빈 칸, □ 칸
const t = say('table', doc.createTable(0, para, 0, 3, 2));
const tp = t.paraIdx ?? para;
const ci = t.controlIdx ?? 0;
const cell = (idx, text) => say('cell', doc.insertTextInCellByPath(0, tp, JSON.stringify([{ controlIndex: ci, cellIndex: idx, cellParaIndex: 0 }]), 0, text));
cell(0, '학생 성명');
cell(2, '생년월일');
cell(4, '동의 여부');
cell(5, '□ 예   □ 아니요');

writeFileSync(join(here, 'consent-checkbox.hwp'), doc.exportHwp());
writeFileSync(join(here, 'consent-checkbox.hwpx'), doc.exportHwpx());

// 한 번에 채우기: 표 위 제목("■ 학생 정보", "■ 보호자")이 역할을 정한다.
// 학생 표 5칸(성명·생년월일·학교·학년·반), 보호자 표 4줄 중 3칸(성명·연락처·주소, "관계"는 채우지 않는다).
{
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  let p = 0;
  const ln = (text) => {
    say('insert', d.insertText(0, p, 0, text));
    say('split', d.splitParagraph(0, p, [...text].length));
    p += 1;
  };
  const table = (labels) => {
    const t = say('table', d.createTable(0, p, 0, labels.length, 2));
    const tp = t.paraIdx ?? p;
    const ci = t.controlIdx ?? 0;
    labels.forEach((l, r) => say('cell', d.insertTextInCellByPath(0, tp, JSON.stringify([{ controlIndex: ci, cellIndex: r * 2, cellParaIndex: 0 }]), 0, l)));
    p = tp + 1;
    // 표 뒤에 빈 문단이 있어야 다음 글을 이어 쓸 수 있다.
    if (p >= d.getParagraphCount(0)) say('split', d.splitParagraph(0, tp, 0));
  };
  ln('2026학년도 교외체험학습 신청서 (합성 시험 문서)');
  ln('');
  ln('■ 학생 정보');
  table(['성명', '생년월일', '학교', '학년', '반']);
  ln('■ 보호자');
  table(['성명', '관계', '연락처', '주소']);
  ln('위와 같이 교외체험학습을 신청합니다.');
  writeFileSync(join(here, 'field-trip-form.hwp'), d.exportHwp());
}

// 도장·서명 자리 찾기: 본문 줄 두 개와 표 칸 하나에 "(인)"·"(서명)" 표지가 있는 합성 신청서.
{
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  let p = 0;
  const ln = (text) => {
    say('insert', d.insertText(0, p, 0, text));
    say('split', d.splitParagraph(0, p, [...text].length));
    p += 1;
  };
  ln('돌봄 신청서 (합성 시험 문서)');
  ln('');
  ln('위와 같이 신청합니다.');
  ln('');
  ln('2026년 12월 5일');
  ln('보호자 김도어 (인)');
  ln('');
  ln('신청인 서명:');
  writeFileSync(join(here, 'sign-form.hwp'), d.exportHwp());
}

// 사진 칸: 오른쪽에 "사진" 칸(네 줄을 합친 3:4쯤의 칸)이 있는 합성 이력서.
{
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  say('insert', d.insertText(0, 0, 0, '이력서 (합성 시험 문서)'));
  say('split', d.splitParagraph(0, 0, [...'이력서 (합성 시험 문서)'].length));
  const t = say('table', d.createTable(0, 1, 0, 4, 3));
  const tp = t.paraIdx ?? 1, ci = t.controlIdx ?? 0;
  say('merge', d.mergeTableCells(0, tp, ci, 0, 2, 3, 2)); // 사진 칸: 3열 네 줄
  const put = (idx, text) => say('cell', d.insertTextInCellByPath(0, tp, JSON.stringify([{ controlIndex: ci, cellIndex: idx, cellParaIndex: 0 }]), 0, text));
  put(0, '성명'); put(3, '생년월일'); put(5, '연락처'); put(7, '주소'); put(2, '사진');
  for (const i of [0, 3, 5, 7]) say('row', d.setCellProperties(0, tp, ci, i, JSON.stringify({ height: 2900 })));
  // 사진 칸 안쪽이 3:4쯤이 되게: 안쪽 높이 ≈ 11330HU → 안쪽 폭 ≈ 8500HU(여백 1020 더해 9516HU)
  say('width', d.resizeTableCells(0, tp, ci, JSON.stringify([{ cellIdx: 2, widthDelta: -4468 }, { cellIdx: 1, widthDelta: 4468 }])));
  writeFileSync(join(here, 'resume-form.hwp'), d.exportHwp());
}

// 사진·도장 칸이 있는 합성 신청서(HWPX): 학부모 서류.
// 사진 칸(오른쪽, 이력서와 같은 3:4 칸)·학생 표 3칸·보호자 표 2칸·본문 "(인)"·주민등록번호 줄(비워 두어
// 직접 써서 보내기 전 점검 F9를 거치게 한다). 주민등록번호는 내 정보에 저장하지 않으므로 서류에 빈 줄로 둔다.
{
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  let p = 0;
  const ln = (text) => {
    say('insert', d.insertText(0, p, 0, text));
    say('split', d.splitParagraph(0, p, [...text].length));
    p += 1;
  };
  ln('방과후학교 신청서 (합성 시험 문서)');
  ln('');
  ln('■ 학생 정보');
  const t = say('table', d.createTable(0, p, 0, 3, 3)); // 세 줄: 합친 뒤 칸 차례 0 성명, 1 값, 2 사진, 3 생년월일, 4 값, 5 학교, 6 값
  const tp = t.paraIdx ?? p, ci = t.controlIdx ?? 0;
  say('merge', d.mergeTableCells(0, tp, ci, 0, 2, 2, 2)); // 사진 칸: 3열 0~2줄 (시작 줄, 시작 열, 끝 줄, 끝 열)
  const put = (idx, text) => say('cell', d.insertTextInCellByPath(0, tp, JSON.stringify([{ controlIndex: ci, cellIndex: idx, cellParaIndex: 0 }]), 0, text));
  put(0, '성명'); put(3, '생년월일'); put(5, '학교'); put(2, '사진');
  for (const i of [0, 3, 5]) say('row', d.setCellProperties(0, tp, ci, i, JSON.stringify({ height: 4700 }))); // 세 줄 합쳐 사진 칸이 3:4(증명사진 35 x 45 mm)
  say('width', d.resizeTableCells(0, tp, ci, JSON.stringify([{ cellIdx: 2, widthDelta: -4468 }, { cellIdx: 1, widthDelta: 4468 }])));
  p = tp + 1;
  if (p >= d.getParagraphCount(0)) say('split', d.splitParagraph(0, tp, 0));
  ln(''); // 표와 머리글 사이 두 줄(첫 줄은 표 차지 표시 다음 빈 문단)
  ln('');
  ln('■ 보호자');
  const g = say('table', d.createTable(0, p, 0, 2, 2));
  const gp = g.paraIdx ?? p, gi = g.controlIdx ?? 0;
  say('cell', d.insertTextInCellByPath(0, gp, JSON.stringify([{ controlIndex: gi, cellIndex: 0, cellParaIndex: 0 }]), 0, '성명'));
  say('cell', d.insertTextInCellByPath(0, gp, JSON.stringify([{ controlIndex: gi, cellIndex: 2, cellParaIndex: 0 }]), 0, '연락처'));
  p = gp + 1;
  if (p >= d.getParagraphCount(0)) say('split', d.splitParagraph(0, gp, 0));
  ln('');
  ln('학생 주민등록번호:');
  ln('');
  ln('위와 같이 신청합니다.');
  ln('2026년 12월 17일');
  ln('보호자 성명:            (인)');
  writeFileSync(join(here, 'photo-stamp-form.hwpx'), d.exportHwpx());
}

// 보내기 전 점검: 가짜 주민등록번호·계좌번호가 본문에 있는 합성 서류.
{
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  let p = 0;
  const ln = (text) => {
    say('insert', d.insertText(0, p, 0, text));
    say('split', d.splitParagraph(0, p, [...text].length));
    p += 1;
  };
  ln('환급 신청서 (합성 시험 문서)');
  ln('');
  ln('보호자 주민등록번호: 900101-1234568');
  ln('환급 계좌: 국민은행 계좌 123456-01-123456');
  ln('연락처: 010-1234-5678');
  writeFileSync(join(here, 'pii-form.hwp'), d.exportHwp());
}

// 보내기 전 점검 PDF판: 가짜 주민등록번호가 글자층에 있는 합성 한 쪽 PDF.
{
  const { PDFDocument: PD, StandardFonts: SF } = require(join(app, 'node_modules/pdf-lib'));
  const doc = await PD.create();
  const f = await doc.embedFont(SF.Helvetica);
  const pg = doc.addPage([420, 300]);
  pg.drawText('Guardian RRN 900101-1234568', { x: 30, y: 220, size: 14, font: f });
  pg.drawText('Phone 010-1234-5678', { x: 30, y: 190, size: 14, font: f });
  writeFileSync(join(here, 'pii-form.pdf'), await doc.save());
}

// 입력 칸 없는 PDF: 스캔본처럼 글자만 있다.
const { PDFDocument, StandardFonts } = require(join(app, 'node_modules/pdf-lib'));
const fontkit = require(join(app, 'node_modules/@pdf-lib/fontkit'));
const pdf = await PDFDocument.create();
pdf.registerFontkit(fontkit);
const kr = await pdf.embedFont(readFileSync(join(app, 'src/fonts/NotoSansKR-Form.woff')), { subset: true });
const page = pdf.addPage([595, 842]);
const rows = [
  [60, 770, 18, '개인정보 수집·이용 동의서 (합성 시험 문서)'],
  [60, 700, 12, '1. 수집 항목: 성명, 연락처'],
  [60, 676, 12, '2. 이용 목적: 체험학습 안내'],
  [60, 540, 12, '날짜:'],
  [60, 510, 12, '성명:                                  (서명)'],
  [60, 480, 12, '연락처:'],
];
for (const [x, y, size, text] of rows) page.drawText(text, { x, y, size, font: kr });
// 번들 양식 글꼴에 □ 글리프가 없어 네모는 선으로 그린다(스캔본의 네모 칸처럼).
const { rgb } = require(join(app, 'node_modules/pdf-lib'));
let cx = 60;
for (const part of ['위 내용에 동의합니다.', '[]', '동의함', '[]', '동의하지 않음']) {
  if (part === '[]') {
    page.drawRectangle({ x: cx, y: 619, width: 10, height: 10, borderWidth: 0.9, borderColor: rgb(0, 0, 0), color: rgb(1, 1, 1) });
    cx += 16;
  } else {
    page.drawText(part, { x: cx, y: 620, size: 12, font: kr });
    cx += kr.widthOfTextAtSize(part, 12) + 22;
  }
}
writeFileSync(join(here, 'consent-nofield.pdf'), await pdf.save());

// pii-form.docx: 보내기 전 점검 확인용. 만드는 법은 ooxml-fixtures.mjs.
writeFileSync(join(here, 'pii-form.docx'), (await import('./ooxml-fixtures.mjs')).piiDocx());
console.log('ok');
