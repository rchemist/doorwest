// 구형 Office 읽기 시험: OLE 형식 판별, DOC·PPT 글자 추출, 글자 처리 도우미, XLS(SheetJS) 읽기.
// 합성 문서(fixtures/legacy-*.doc|ppt|xls, make-legacy-fixtures.mjs)만 쓴다. 번호는 모두 가짜다.
// 사용: cd apps/mobile && node --test fixtures/legacy-text.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, '..');
const bytes = (f) => new Uint8Array(readFileSync(join(here, f)));
const { kindOf, sniffKind } = await import(join(app, 'src/docs.ts'));
const { blocksOf, cleanDocText, extractDoc, extractPpt, legacyKindOf, LegacyError } = await import(join(app, 'src/office-legacy-text.ts'));

test('확장자: doc·xls·ppt를 구형 형식으로 안다', () => {
  assert.equal(kindOf('이력서.DOC'), 'DOC');
  assert.equal(kindOf('명단.xls'), 'XLS');
  assert.equal(kindOf('안내.ppt'), 'PPT');
  assert.equal(kindOf('a.docx'), 'DOCX');
});

test('내용으로 형식 판별: OLE 안의 스트림 이름으로 DOC·XLS·PPT·HWP를 가른다', () => {
  assert.equal(sniffKind(bytes('legacy-form.doc')), 'DOC');
  assert.equal(sniffKind(bytes('legacy-sheet.xls')), 'XLS');
  assert.equal(sniffKind(bytes('legacy-slides.ppt')), 'PPT');
  assert.equal(sniffKind(bytes('consent-checkbox.hwp')), 'HWP');
  assert.equal(sniffKind(bytes('pii-form.docx')), 'DOCX');
});

test('DOC: 문단·표·줄바꿈을 읽고 링크 필드 명령은 걷는다', () => {
  const d = bytes('legacy-form.doc');
  assert.equal(legacyKindOf(d), 'DOC');
  const blocks = extractDoc(d);
  const flat = JSON.stringify(blocks);
  assert.ok(blocks.some((b) => b.t === 'p' && b.text === '이력서 양식(합성)'));
  assert.ok(blocks.some((b) => b.t === 'p' && b.text.includes('링크 글자')));
  assert.ok(!flat.includes('HYPERLINK'), '필드 명령은 보이지 않는다');
  assert.ok(blocks.some((b) => b.t === 'p' && b.text === '둘째 문단\n줄바꿈 뒤 글자'));
  const table = blocks.find((b) => b.t === 'table');
  assert.ok(table, '표가 있다');
  const cells = table.rows.flat();
  for (const c of ['성명', '홍길동', '010-1234-5678', '주민등록번호', '900101-1234568', '비고']) assert.ok(cells.includes(c), c);
  assert.ok(blocks.some((b) => b.t === 'p' && b.text.includes('123456-01-123456')));
});

test('PPT: 장마다 글자 줄을 읽는다(글상자 포함, 같은 글 중복 없음)', () => {
  const p = bytes('legacy-slides.ppt');
  assert.equal(legacyKindOf(p), 'PPT');
  const slides = extractPpt(p);
  assert.equal(slides.length, 2);
  const one = [slides[0].title, ...slides[0].lines];
  for (const t of ['학부모 안내(합성)', '첫째 항목 가나다', '주민번호 900101-1234568', '글상자 안의 글자']) assert.equal(one.filter((x) => x === t).length, 1, t);
  const two = [slides[1].title, ...slides[1].lines];
  assert.ok(two.includes('둘째 장 제목') && two.includes('English line two'));
});

test('형식이 아닌 바이트와 다른 OLE는 LegacyError', () => {
  assert.throws(() => legacyKindOf(new Uint8Array([1, 2, 3, 4])), LegacyError);
  assert.throws(() => extractDoc(bytes('legacy-sheet.xls')), (e) => e instanceof LegacyError && e.reason === 'format');
  assert.throws(() => extractPpt(bytes('legacy-form.doc')), (e) => e instanceof LegacyError && e.reason === 'format');
  assert.equal(legacyKindOf(bytes('legacy-sheet.xls')), null);
});

test('cleanDocText: 필드 명령·그림 표식을 걷고 줄바꿈을 정리한다', () => {
  assert.equal(cleanDocText('가\x13 HYPERLINK "http://x" \x14나다\x15라\x01\x0b마\x09바\r'), '가나다라\n마 바\r');
  assert.equal(cleanDocText('a\x13 FIELD \x13 INNER \x14값\x15\x15b'), 'ab');
});

test('blocksOf: 문단·표(칸 끝 \\x07)를 가르고 빈 문단은 하나로 줄인다', () => {
  const b = blocksOf('제목\r\r\r내용\r가\x07나\x07\x07다\x07\x07끝\r');
  assert.deepEqual(b.map((x) => x.t), ['p', 'p', 'p', 'table', 'p']);
  assert.deepEqual(b[3].rows, [['가', '나'], ['다']]);
  assert.equal(b[4].text, '끝');
});

test('XLS: SheetJS가 BIFF를 읽는다(기존 XLSX 화면 경로가 쓰는 read)', () => {
  const XLSX = createRequire(import.meta.url)(join(app, 'node_modules/xlsx'));
  const wb = XLSX.read(bytes('legacy-sheet.xls'), { type: 'array', dense: true, cellStyles: true, cellDates: true });
  assert.deepEqual(wb.SheetNames, ['명단', '메모']);
  assert.equal(wb.Sheets['명단']['!data'][1][1].v, '900101-1234568');
  assert.equal(wb.Sheets['명단']['!data'][2][3].v, 92.5);
});

// ── PPT 증분 저장 이력 / 큰 TextBytesAtom (합성 CFB) ──
const { CFB } = await import(join(app, 'node_modules/xlsx/xlsx.mjs'));
const w16 = (v) => [v & 255, (v >> 8) & 255];
const w32 = (v) => [v & 255, (v >> 8) & 255, (v >> 16) & 255, (v >>> 24) & 255];
const rec = (ver, inst, type, data) => [...w16((inst << 4) | ver), ...w16(type), ...w32(data.length), ...data];
const bytesAtom = (str) => rec(0, 0, 0x0fa8, [...Buffer.from(str, 'latin1')]);
const slide = (txt) => rec(0xf, 0, 0x03ee, [...rec(0, 0, 0x0f9f, w32(1)), ...bytesAtom(txt)]);
function buildPpt({ stale }) {
  // 스트림: [옛 슬라이드(지운 글)] [슬라이드A] [문서] [PersistDir] [UserEdit]
  let out = [];
  const at = {};
  const put = (k, b) => { at[k] = out.length; out = out.concat(b); };
  if (stale) put('stale', slide('DELETEDSECRET'));
  put('s1', slide('KEEPSLIDE'));
  const list = rec(0xf, 0, 0x0ff0, [...rec(0, 0, 0x03f3, [...w32(2), ...w32(0), ...w32(256), ...w32(0)])]);
  put('doc', rec(0xf, 0, 0x03e8, list));
  put('dir', rec(0, 0, 0x1772, [...w32((2 << 20) | 1), ...w32(at.doc), ...w32(at.s1)])); // id1=문서, id2=장
  put('edit', rec(0, 0, 0x0ff5, [...w32(2), ...w32(0), ...w32(0), ...w32(at.dir), ...w32(1), ...w32(3)]));
  const cu = [...w16(0), ...w16(0x0ff6), ...w32(20), ...w32(20), ...w32(0xe391c05f), ...w32(at.edit), ...w16(0), ...w16(0), ...w16(0), ...w16(0)];
  const cfb = CFB.utils.cfb_new();
  CFB.utils.cfb_add(cfb, 'PowerPoint Document', Uint8Array.from(out));
  CFB.utils.cfb_add(cfb, 'Current User', Uint8Array.from(cu));
  return new Uint8Array(CFB.write(cfb, { type: 'buffer' }));
}

test('PPT: 증분 저장으로 지워진 옛 장 글자는 읽지 않는다', () => {
  const clean = extractPpt(buildPpt({ stale: false }));
  assert.equal(clean.length, 1);
  const dirty = extractPpt(buildPpt({ stale: true }));
  assert.equal(dirty.length, 1);
  const all = JSON.stringify(dirty);
  assert.ok(all.includes('KEEPSLIDE'));
  assert.ok(!all.includes('DELETEDSECRET'), '지운 장의 글자가 보임');
});

test('PPT: 큰 TextBytesAtom(수십만 바이트)도 열린다', () => {
  const big = 'A'.repeat(300000);
  const s = slide(big);
  const cfb = CFB.utils.cfb_new();
  CFB.utils.cfb_add(cfb, 'PowerPoint Document', Uint8Array.from(s));
  const out = extractPpt(new Uint8Array(CFB.write(cfb, { type: 'buffer' })));
  assert.equal(out.length, 1);
});
