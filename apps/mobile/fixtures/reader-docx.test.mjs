// 읽기 모드 시험: DOCX XML → 읽기 모델(reader-docx.ts). 순수 함수라 DOM 없이 node가 바로 읽는다.
// 화면(읽기 화면·쪽 보기 복귀)은 headless E2E(e2e-tools.mjs)가 본다.
// 사용: cd apps/mobile && node --test fixtures/reader-docx.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { unzipSync, strFromU8 } from 'fflate';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const D = await import(join(app, 'src/reader-docx.ts'));
const W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
const doc = (body) => `<?xml version="1.0"?><w:document ${W}><w:body>${body}</w:body></w:document>`;
const run = (t, rpr = '') => `<w:r>${rpr ? `<w:rPr>${rpr}</w:rPr>` : ''}<w:t xml:space="preserve">${t}</w:t></w:r>`;
const para = (inner, ppr = '') => `<w:p>${ppr ? `<w:pPr>${ppr}</w:pPr>` : ''}${inner}</w:p>`;

test('XML 읽개: 접두어·속성·엔티티·CDATA', () => {
  const r = D.parseXml('<?xml version="1.0"?><a:x b:k="1 &amp; 2"><a:y/><a:z><![CDATA[<q>]]>&#xAC00;&lt;</a:z></a:x>');
  const x = r.c[0];
  assert.equal(x.n, 'x');
  assert.equal(x.a.k, '1 & 2');
  assert.equal(x.c.length, 2);
  assert.equal(x.c[1].t, '<q>가<');
});

test('pii-form.docx: 문단이 순서대로, 쪼개진 run은 한 문단으로', () => {
  const z = unzipSync(readFileSync(join(app, 'fixtures/pii-form.docx')));
  const r = D.docxToBlocks(strFromU8(z['word/document.xml']), null);
  const texts = r.blocks.map((b) => b.text);
  assert.deepEqual(texts, ['개인정보 확인서', '주민등록번호: 900101-1234568', '환급 계좌: 국민 123456-01-123456', '연락처: 010-1234-5678']);
  assert.equal(r.count, 4);
  assert.deepEqual(r.pages, [0, 0, 0, 0]);
});

test('굵기·정렬·크기 배수: 제목은 크게, 본문은 1배', () => {
  const x = doc(
    para(run('가을 운동회', '<w:b/><w:sz w:val="40"/>'), '<w:jc w:val="center"/>') +
    para(run('본문 하나', '<w:sz w:val="20"/>')) + para(run('본문 둘', '<w:sz w:val="20"/>')) + para(run('본문 셋', '<w:sz w:val="20"/>')),
  );
  const [h, a] = D.docxToBlocks(x).blocks;
  assert.equal(h.bold, true);
  assert.equal(h.align, 'center');
  assert.equal(h.scale, 1.8); // 20pt / 10pt = 2배 → 상한 1.8
  assert.equal(a.bold, false);
  assert.equal(a.scale, 1);
});

test('스타일: basedOn 상속과 문서 기본 크기', () => {
  const styles = `<w:styles ${W}><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>` +
    '<w:style w:type="paragraph" w:styleId="Base"><w:rPr><w:b/></w:rPr></w:style>' +
    '<w:style w:type="paragraph" w:styleId="H1"><w:basedOn w:val="Base"/><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:sz w:val="44"/></w:rPr></w:style></w:styles>';
  const x = doc(para(run('제목'), '<w:pStyle w:val="H1"/>') + para(run('본문 가')) + para(run('본문 나')));
  const [h, a] = D.docxToBlocks(x, styles).blocks;
  assert.equal(h.bold, true);
  assert.equal(h.align, 'center');
  assert.equal(h.scale, 1.8);
  assert.equal(a.scale, 1);
  assert.equal(a.bold, false);
});

test('표: 칸 격자, 가로 병합(gridSpan), 세로 병합(vMerge)', () => {
  const tc = (t, pr = '') => `<w:tc>${pr ? `<w:tcPr>${pr}</w:tcPr>` : ''}${para(run(t))}</w:tc>`;
  const x = doc(`<w:tbl><w:tr>${tc('구분', '<w:vMerge w:val="restart"/>')}${tc('이름')}${tc('값')}</w:tr><w:tr>${tc('', '<w:vMerge/>')}${tc('합계', '<w:gridSpan w:val="2"/>')}</w:tr></w:tbl>`);
  const t = D.docxToBlocks(x).blocks[0];
  assert.equal(t.kind, 'table');
  assert.equal(t.rows, 2);
  assert.equal(t.cols, 3);
  const by = (txt) => t.cells.find((c) => c.text === txt);
  assert.equal(by('구분').rowSpan, 2);
  assert.equal(by('합계').colSpan, 2);
  assert.equal(by('합계').col, 1);
  assert.equal(t.cells.length, 4); // 이어지는 세로 병합 칸은 따로 만들지 않는다
});

test('쪽 나눔: 쪽 나눔 br·lastRenderedPageBreak·다음 쪽 구역·pageBreakBefore, 문단 앞 표식은 새 쪽의 첫 문단', () => {
  const x = doc(
    para(run('1쪽 글')) +
    para('<w:r><w:br w:type="page"/></w:r>') +
    para('<w:r><w:lastRenderedPageBreak/><w:t>2쪽 글</w:t></w:r>') +
    para(run('3쪽 글'), '<w:pageBreakBefore/>') +
    para(run('4쪽 글'), '<w:sectPr><w:type w:val="nextPage"/></w:sectPr>') +
    para(run('5쪽 글')),
  );
  const r = D.docxToBlocks(x);
  const pageOf = (t) => r.pages[r.blocks.find((b) => b.text === t).ord];
  assert.equal(pageOf('1쪽 글'), 0);
  assert.equal(pageOf('2쪽 글'), 2); // br 나눔(1) + 문단 앞 lastRenderedPageBreak(2)
  assert.equal(pageOf('3쪽 글'), 3);
  assert.equal(pageOf('4쪽 글'), 3);
  assert.equal(pageOf('5쪽 글'), 4);
});

test('소스: 순번 범위, 쪽 ↔ 순번, 그려진 쪽 수를 넘지 않는다', () => {
  const x = doc(para(run('가')) + para('<w:r><w:br w:type="page"/></w:r>') + para(run('나')) + para('<w:r><w:br w:type="page"/></w:r>') + para(run('다')));
  const s = D.docxSource(D.docxToBlocks(x), 2); // 화면엔 2쪽만 그려졌다
  assert.equal(s.count, 5);
  assert.deepEqual(s.extract(0, 5).map((b) => b.text), ['가', '나', '다']);
  assert.deepEqual(s.extract(2, 3).map((b) => b.text), ['나']);
  assert.equal(s.pageOf(4), 1); // 3쪽째(다)가 2쪽으로 눌린다
  assert.equal(s.ordOfPage(0), 0);
  assert.equal(s.ordOfPage(1), 2); // 쪽 나눔만 든 문단(순번 1)은 앞 쪽에 남는다
});

test('글머리표 문단·그림: 점이 붙고 관계 번호로 주소를 얻는다, 지운 글(w:del)은 뺀다', () => {
  const x = doc(
    para(run('항목'), '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>') +
    para('<w:r><w:drawing><a:graphic xmlns:a="x"><a:blip r:embed="rId5" xmlns:r="y"/></a:graphic></w:drawing></w:r>') +
    para(`${run('남는 글')}<w:del><w:r><w:delText>지운 글</w:delText></w:r></w:del>`),
  );
  const r = D.docxToBlocks(x, null, (rid) => (rid === 'rId5' ? 'blob:img' : null));
  assert.equal(r.blocks[0].text, '• 항목');
  assert.deepEqual(r.blocks[1], { kind: 'image', ord: 1, src: 'blob:img' });
  assert.equal(r.blocks[2].text, '남는 글');
  assert.equal(D.docxToBlocks(x).blocks.some((b) => b.kind === 'image'), false); // 주소 못 얻으면 그림은 건너뜀
});
