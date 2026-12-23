// 합성 PPTX 생성기(pptx-fixtures.mjs) 구조 시험: 모든 덱이 열리는 OPC 패키지인지(XML 정상·관계 대상 존재·콘텐츠 타입 연결)와
// 범위(프리셋 187종, 차트 종류, 표 병합)를 갖췄는지 본다. 사용: cd apps/mobile && node --test fixtures/pptx-fixtures.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path, { posix } from 'node:path';
import { fileURLToPath } from 'node:url';
import { FIXTURE_NAMES, PRESET_NAMES, CHART_KINDS, pptxFixtures } from './pptx-fixtures.mjs';

const app = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const req = createRequire(path.join(app, 'package.json'));
const { unzipSync, strFromU8 } = req('fflate');
const { XMLValidator } = req('fast-xml-parser');
const decks = pptxFixtures();
const unzip = (name) => unzipSync(decks[name]);
const text = (name, part) => strFromU8(unzip(name)[part]);

test('프리셋 도형은 187종이고 겹치지 않는다', () => {
  assert.equal(PRESET_NAMES.length, 187);
  assert.equal(new Set(PRESET_NAMES).size, 187);
});

test('덱 목록: 기능별 17개', () => {
  assert.equal(FIXTURE_NAMES.length, 17);
  for (const n of ['shapes-grid', 'korean-text', 'tables', 'charts', 'images-crop', 'group-rotate-flip', 'placeholders-inherit', 'large-200']) assert.ok(n in decks, n);
});

for (const name of FIXTURE_NAMES) {
  test(`${name}: OPC 패키지가 온전하다`, () => {
    const z = unzip(name);
    assert.equal(Object.keys(z)[0], '[Content_Types].xml');
    for (const [k, v] of Object.entries(z)) {
      if (!/\.(xml|rels)$/.test(k)) continue;
      const ok = XMLValidator.validate(strFromU8(v));
      assert.equal(ok, true, `${k}: ${JSON.stringify(ok)}`);
    }
    const ct = strFromU8(z['[Content_Types].xml']);
    for (const m of ct.matchAll(/PartName="\/([^"]+)"/g)) assert.ok(m[1] in z, `콘텐츠 타입 대상 없음: ${m[1]}`);
    for (const [k, v] of Object.entries(z)) {
      if (!k.endsWith('.rels')) continue;
      const base = posix.dirname(posix.dirname(k));
      for (const m of strFromU8(v).matchAll(/Target="([^"]+)"(?: TargetMode="([^"]+)")?/g)) {
        if (m[2] === 'External') continue;
        const target = m[1].startsWith('/') ? m[1].slice(1) : posix.normalize(posix.join(base === '.' ? '' : base, m[1]));
        assert.ok(target in z, `${k}: 관계 대상 없음 ${target}`);
      }
    }
    const slides = [...strFromU8(z['ppt/presentation.xml']).matchAll(/<(?:p|pr):sldId /g)].length;
    assert.equal(slides, Object.keys(z).filter((k) => /^ppt\/slides\/slide\d+\.xml$/.test(k)).length);
  });
}

test('shapes-grid: 모든 프리셋이 한 장에 쓰인다', () => {
  const used = [...text('shapes-grid', 'ppt/slides/slide1.xml').matchAll(/<a:prstGeom prst="([^"]+)"/g)].map((m) => m[1]);
  for (const p of PRESET_NAMES) assert.ok(used.includes(p), p);
});

test('charts: 차트 종류와 파트', () => {
  assert.ok(CHART_KINDS.length >= 6);
  const z = unzip('charts');
  const charts = Object.keys(z).filter((k) => /^ppt\/charts\/chart\d+\.xml$/.test(k));
  assert.equal(charts.length, CHART_KINDS.length);
  const all = charts.map((k) => strFromU8(z[k])).join('\n');
  for (const tag of ['barChart', 'lineChart', 'pieChart', 'areaChart', 'scatterChart', 'doughnutChart', 'radarChart']) assert.match(all, new RegExp(`<c:${tag}>`), tag);
});

test('tables: 병합 속성과 파일에 정의된 스타일', () => {
  const xml = text('tables', 'ppt/slides/slide1.xml');
  for (const a of ['gridSpan="2"', 'rowSpan="2"', 'hMerge="1"', 'vMerge="1"']) assert.ok(xml.includes(a), a);
  assert.match(text('tables', 'ppt/tableStyles.xml'), /D3A1B2C4-0000-4000-8000-00D00E57E571/);
});

test('korean-text: 자동 맞춤 세 가지와 세로쓰기', () => {
  const xml = text('korean-text', 'ppt/slides/slide3.xml');
  assert.match(xml, /normAutofit fontScale="70000" lnSpcReduction="20000"/);
  assert.match(xml, /<a:spAutoFit\/>/);
  assert.match(xml, /<a:noAutofit\/>/);
  assert.match(text('vertical-text', 'ppt/slides/slide1.xml'), /vert="eaVert"/);
});

test('prefix-variant: a:/p:/r: 접두어가 쓰이지 않는다', () => {
  const xml = text('prefix-variant', 'ppt/slides/slide1.xml');
  assert.doesNotMatch(xml, /<a:|<p:|\sr:id=/);
  assert.match(xml, /<pr:sld /);
});

test('large-200: 200장', () => {
  assert.equal(Object.keys(unzip('large-200')).filter((k) => /^ppt\/slides\/slide\d+\.xml$/.test(k)).length, 200);
});

test('altcontent-unknown: 모르는 파트와 확장이 든다', () => {
  const z = unzip('altcontent-unknown');
  assert.ok('customXml/item1.xml' in z && 'ppt/dwUnknown/unknown1.xml' in z);
  assert.match(strFromU8(z['ppt/slides/slide1.xml']), /mc:AlternateContent[\s\S]*p:extLst/);
});
