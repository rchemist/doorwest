// 읽기 모드 시험: 읽기 모델·HTML 만들기(순수 함수)와 엔진에서 문단·표·그림을 뽑는 reader-hwp.ts.
// 화면(쪽 보기 ↔ 읽기 화면, 글자 크기, 자리 유지)은 headless E2E(e2e-tools.mjs)가 본다.
// 사용: cd apps/mobile && node --test fixtures/reader-model.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
globalThis.measureTextWidth = (font, text) => {
  const px = Number(/(\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? 16);
  let w = 0;
  for (const ch of text) w += /[ᄀ-ᇿ㄰-㆏가-힯一-鿿□☑]/.test(ch) ? px : px * 0.55;
  return w;
};
const rh = await import(join(app, 'vendor/rhwp-core/rhwp.js'));
await rh.default({ module_or_path: readFileSync(join(app, 'vendor/rhwp-core/rhwp_bg.wasm')) });
const M = await import(join(app, 'src/reader-model.ts'));
const { openHwpSource } = await import(join(app, 'src/reader-hwp.ts'));

const cell = (row, col, text, rowSpan = 1, colSpan = 1) => ({ row, col, rowSpan, colSpan, text });
const fixture = (n) => new rh.HwpDocument(readFileSync(join(app, 'fixtures', n)));
const say = (label, r) => { const j = JSON.parse(r); if (j.ok === false) throw new Error(`${label}: ${r}`); return j; };

// ── 순수 함수 ──────────────────────────────────────────────
test('글자 크기 단계는 6개이고 모두 16px 이상, 범위 밖 값은 끝 단계로', () => {
  assert.equal(M.READ_SIZES.length, 6);
  assert.ok(M.READ_SIZES.every((n) => n >= 16));
  assert.equal(M.clampSizeIdx(-3), 0);
  assert.equal(M.clampSizeIdx(99), 5);
  assert.equal(M.clampSizeIdx(NaN), M.READ_SIZE_DEFAULT);
});

test('문단 크기 배수: 본문보다 작게는 하지 않고 제목은 1.8배까지', () => {
  assert.equal(M.scaleFor(10, 10), 1);
  assert.equal(M.scaleFor(8, 10), 1);
  assert.equal(M.scaleFor(15, 10), 1.5);
  assert.equal(M.scaleFor(40, 10), 1.8);
  assert.equal(M.scaleFor(0, 10), 1);
  assert.equal(M.baseSize([10, 10, 16, 10, 9]), 10);
  assert.equal(M.baseSize([]), 10);
});

test('표 모드: 2열 짝은 줄 목록, 5열 이상은 가로 카드, 머리 있는 긴 3열은 줄 카드', () => {
  const two = { rows: 2, cols: 2, cells: [cell(0, 0, '성명'), cell(0, 1, ''), cell(1, 0, '학년'), cell(1, 1, '3')] };
  assert.equal(M.tableMode(two), 'list');
  assert.equal(M.tableMode({ rows: 2, cols: 5, cells: [] }), 'wide');
  const cells = [cell(0, 0, '품목'), cell(0, 1, '수량'), cell(0, 2, '금액')];
  for (let r = 1; r <= 5; r++) cells.push(cell(r, 0, `물건${r}`), cell(r, 1, `${r}`), cell(r, 2, `${r}00원`));
  assert.equal(M.tableMode({ rows: 6, cols: 3, cells }), 'header');
  // 같은 모양이어도 줄이 적으면(라벨·값 4열 서식과 구별이 안 되므로) 줄 목록
  assert.equal(M.tableMode({ rows: 3, cols: 3, cells: cells.slice(0, 9) }), 'list');
});

test('줄 목록 HTML: 칸 이름과 값을 짝짓고 빈 값은 "비어 있음", 글에 든 <>&는 이스케이프', () => {
  const html = M.tableHtml({ kind: 'table', ord: 3, rows: 3, cols: 2, cells: [cell(0, 0, '성명'), cell(0, 1, '홍<길>동'), cell(1, 0, '학교'), cell(1, 1, ''), cell(2, 0, '메모'), cell(2, 1, 'a&b\n둘째 줄')] });
  assert.match(html, /<dt>성명<\/dt><dd>홍&lt;길&gt;동<\/dd>/);
  assert.match(html, /<dt>학교<\/dt><dd class="rd-empty">비어 있음<\/dd>/);
  assert.match(html, /<dd>a&amp;b<br>둘째 줄<\/dd>/);
  assert.match(html, /data-ord="3"/);
});

test('4열 서식(이름·값·이름·값)은 줄마다 두 쌍으로, 여러 줄에 걸친 첫 칸은 묶음 제목으로', () => {
  const four = M.tableHtml({ kind: 'table', ord: 0, rows: 1, cols: 4, cells: [cell(0, 0, '성명'), cell(0, 1, '가'), cell(0, 2, '학년'), cell(0, 3, '3')] });
  assert.equal((four.match(/<dt>/g) ?? []).length, 2);
  const grp = M.tableHtml({ kind: 'table', ord: 0, rows: 2, cols: 3, cells: [cell(0, 0, '보호자', 2), cell(0, 1, '성명'), cell(0, 2, '나'), cell(1, 1, '연락처'), cell(1, 2, '010')] });
  assert.match(grp, /<div class="rd-group">보호자<\/div>/);
  assert.match(grp, /<dt>연락처<\/dt><dd>010<\/dd>/);
});

test('넓은 표는 칸 병합을 살린 진짜 표를 가로로 미는 카드에 담는다', () => {
  const html = M.tableHtml({ kind: 'table', ord: 1, rows: 2, cols: 5, cells: [cell(0, 0, 'A', 1, 2), cell(0, 2, 'B'), cell(0, 3, 'C'), cell(0, 4, 'D'), cell(1, 0, '1'), cell(1, 1, '2'), cell(1, 2, '3'), cell(1, 3, '4'), cell(1, 4, '5')] });
  assert.match(html, /class="rd-xscroll"[^>]*tabindex="0"/);
  assert.match(html, /<th colspan="2">A<\/th>/);
});

test('빈 문단·글 없는 표는 그리지 않고, 정렬·굵기·제목 크기만 살린다', () => {
  assert.equal(M.paraHtml({ kind: 'para', ord: 0, text: '  ', scale: 1, bold: false, align: 'left' }), '');
  assert.equal(M.tableHtml({ kind: 'table', ord: 0, rows: 1, cols: 2, cells: [cell(0, 0, ''), cell(0, 1, '')] }), '');
  const h = M.paraHtml({ kind: 'para', ord: 7, text: '제목', scale: 1.5, bold: true, align: 'center' });
  assert.match(h, /class="rd-p rd-b rd-center rd-h"/);
  assert.match(h, /--k:1.5/);
});

// ── 엔진에서 뽑기(합성 fixture) ─────────────────────────────
test('체험학습 신청서: 제목·표 두 장(칸 이름과 빈 값)·맺음말이 문서 순서로', () => {
  const d = fixture('field-trip-form.hwp');
  const src = openHwpSource(d);
  const blocks = src.extract(0, src.count);
  assert.deepEqual(blocks.map((b) => b.kind), ['para', 'para', 'table', 'para', 'table', 'para']);
  assert.deepEqual(blocks.map((b) => b.ord), [0, 2, 3, 4, 5, 6]);
  const t = blocks[2];
  const label = (c) => t.cells.find((k) => k.row === c)?.text;
  assert.deepEqual([0, 1, 2, 3, 4].map(label), ['성명', '생년월일', '학교', '학년', '반']);
  const html = M.blocksHtml(blocks);
  assert.match(html, /<dt>성명<\/dt><dd class="rd-empty">/);
  assert.match(html, /■ 학생 정보/);
  assert.match(html, /위와 같이 교외체험학습을 신청합니다\./);
  d.free();
});

test('읽기는 문서를 바꾸지 않는다: 뽑은 뒤 저장해도 같은 바이트', () => {
  const d = fixture('resume-form.hwp');
  const before = d.exportHwp();
  const src = openHwpSource(d);
  src.extract(0, src.count);
  src.pageOf(0); src.ordOfPage(0);
  assert.deepEqual(Buffer.from(d.exportHwp()), Buffer.from(before));
  d.free();
});

test('여러 쪽 문서: 쪽 ↔ 문단 순번이 맞물린다(쪽 시작 문단 → 그 문단의 쪽)', () => {
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  for (let p = 0; p < 160; p++) {
    say('insert', d.insertText(0, p, 0, `${p + 1}번째 문단입니다. 읽기 모드 시험용 합성 글.`));
    say('split', d.splitParagraph(0, p, [...`${p + 1}번째 문단입니다. 읽기 모드 시험용 합성 글.`].length));
  }
  assert.ok(d.pageCount() >= 3, `쪽 ${d.pageCount()}`);
  const src = openHwpSource(d);
  assert.equal(src.ordOfPage(0), 0);
  for (let page = 1; page < d.pageCount(); page++) {
    const o = src.ordOfPage(page);
    assert.equal(src.pageOf(o), page, `쪽 ${page} 시작 문단 ${o}`);
    assert.ok(o === 0 || src.pageOf(o - 1) < page, `앞 문단은 앞 쪽 ${page}`);
  }
  const mid = src.extract(70, 74);
  assert.equal(mid.length, 4);
  assert.equal(mid[0].text.startsWith('71번째'), true);
  d.free();
});

test('그림은 폭에 맞춤 img로 뽑힌다(주소 만들기를 건네야 한다)', () => {
  const png = Uint8Array.from(Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64'));
  const d = rh.HwpDocument.createEmpty();
  d.createBlankDocument();
  say('insert', d.insertText(0, 0, 0, '그림 위 글'));
  say('pic', d.insertPicture(0, 0, 5, '[]', png, 4000, 4000, 1, 1, 'png', '합성 그림'));
  const made = [];
  const src = openHwpSource(d, (mime, data) => { made.push([mime, data.length]); return `blob:fake/${made.length}`; });
  const blocks = src.extract(0, src.count);
  const img = blocks.find((b) => b.kind === 'image');
  assert.ok(img, JSON.stringify(blocks.map((b) => b.kind)));
  assert.match(made[0][0], /^image\//);
  assert.match(M.blocksHtml(blocks), /<figure class="rd-fig"[^>]*><img src="blob:fake\/1"/);
  assert.equal(openHwpSource(d).extract(0, 1).some((b) => b.kind === 'image'), false); // 주소 만들기가 없으면 그림은 건너뜀
  d.free();
});
