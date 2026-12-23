// 합성 가정통신문 만들기(실제 서류 아님). 제출 기한 띠 확인용.
//   node apps/mobile/fixtures/make-notice-fixtures.mjs
// 만드는 것: notice-deadline.hwp("12월 5일(금)까지 제출" 한 줄 + 기한 말 없는 날짜 한 줄),
//   notice-nodeadline.hwp(기한 말 없는 날짜만 — 띠가 뜨면 안 되는 문서). 다른 fixture는 건드리지 않는다.
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, '..');

globalThis.measureTextWidth = (font, text) => {
  const px = Number(/(\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? 16);
  let w = 0;
  for (const ch of text) w += /[ᄀ-ᇿ㄰-㆏가-힯一-鿿□☑]/.test(ch) ? px : px * 0.55;
  return w;
};
const rh = await import(join(app, 'vendor/rhwp-core/rhwp.js'));
await rh.default({ module_or_path: readFileSync(join(app, 'vendor/rhwp-core/rhwp_bg.wasm')) });

function make(file, lines) {
  const doc = rh.HwpDocument.createEmpty();
  doc.createBlankDocument();
  let para = 0;
  for (const text of lines) {
    const r = JSON.parse(doc.insertText(0, para, 0, text));
    if (r.ok === false) throw new Error(`${file}: ${JSON.stringify(r)}`);
    doc.splitParagraph(0, para, [...text].length);
    para += 1;
  }
  writeFileSync(join(here, file), doc.exportHwp());
}

// 기한 말(까지·마감·기한·제출·신청 기간·회신)은 기한 줄에만 둔다. 두 날짜 사이는 30자보다 멀리 띄운다.
const FILLER = '학생들은 편한 옷과 운동화를 신고 오며 도시락과 물병을 각자 챙겨 옵니다. 비가 오면 강당에서 합니다.';
make('notice-deadline.hwp', [
  '2026학년도 가을 운동회 안내 (합성 시험 문서)',
  '운동회 날짜: 11월 30일 오전 10시',
  FILLER,
  FILLER,
  '참가 신청서는 12월 5일(금)까지 제출해 주세요.',
]);
make('notice-nodeadline.hwp', [
  '2026학년도 가을 운동회 안내 (합성 시험 문서)',
  '운동회 날짜: 11월 30일 오전 10시',
  FILLER,
]);
console.log('wrote notice-deadline.hwp, notice-nodeadline.hwp');
