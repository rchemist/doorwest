// 앱에 넣는 견본 PDF(합성 문서)를 만든다. 칸은 PDF 양식 칸이라 '고치기'로 바로 채울 수 있다.
// 사용: node scripts/make-sample-pdf.mjs <글꼴.ttf|otf|woff2> <출력.pdf>
import fs from 'node:fs';
import { PDFDocument, rgb } from 'pdf-lib';
import fontkit from '@pdf-lib/fontkit';

const [fontPath, out] = process.argv.slice(2);
const pdf = await PDFDocument.create();
pdf.registerFontkit(fontkit);
pdf.setTitle('체험학습 신청서 (견본)');
pdf.setCreator('도어웨스트');
// 사용자가 채운 글자는 앱이 저장할 때 자기 글꼴로 넣는다(pdf-write.ts). 여기서는 쓰인 글자만 담는다.
const font = await pdf.embedFont(fs.readFileSync(fontPath), { subset: true });
const page = pdf.addPage([595.28, 841.89]); // A4
const form = pdf.getForm();
const ink = rgb(0.13, 0.13, 0.15);
const grey = rgb(0.45, 0.45, 0.48);
const line = rgb(0.2, 0.2, 0.22);
const head = rgb(0.93, 0.93, 0.92);

const text = (s, x, y, size, color = ink) => page.drawText(s, { x, y, size, font, color });
const center = (s, y, size, color = ink) => text(s, (595.28 - font.widthOfTextAtSize(s, size)) / 2, y, size, color);

center('체험학습 신청서', 760, 24);
center('견본 문서 · 도어웨스트 사용법을 익히는 연습용 양식입니다', 736, 10, grey);

const rows = [
  ['학생 이름', 'student'], ['학년 · 반', 'class'], ['체험 기간', 'period'], ['체험 장소', 'place'],
  ['체험 내용', 'content'], ['보호자 이름', 'guardian'], ['보호자 연락처', 'phone'],
];
const L = 60, W = 475, LW = 130, H = 40;
let y = 700;
for (const [label, name] of rows) {
  page.drawRectangle({ x: L, y: y - H, width: LW, height: H, color: head, borderColor: line, borderWidth: 0.8 });
  page.drawRectangle({ x: L + LW, y: y - H, width: W - LW, height: H, borderColor: line, borderWidth: 0.8 });
  text(label, L + (LW - font.widthOfTextAtSize(label, 12)) / 2, y - H / 2 - 4, 12);
  const f = form.createTextField(name);
  f.addToPage(page, { x: L + LW + 4, y: y - H + 4, width: W - LW - 8, height: H - 8, font, borderWidth: 0, textColor: ink });
  y -= H;
}
text('위와 같이 교외 체험학습을 신청합니다.', L, y - 40, 12);
const date = '신청일:          년        월        일';
text(date, L + W - font.widthOfTextAtSize(date, 12), y - 80, 12);
const sign = '보호자 서명:';
text(sign, L + W - 170, y - 125, 12);
page.drawLine({ start: { x: L + W - 90, y: y - 128 }, end: { x: L + W, y: y - 128 }, thickness: 0.6, color: grey });
center('도어웨스트초등학교장 귀하', y - 200, 15);
form.updateFieldAppearances(font);
fs.writeFileSync(out, await pdf.save());
console.log('wrote', out);
