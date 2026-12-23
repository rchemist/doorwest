// crates/dw-pptx wasm 빌드 스모크: 빌드 스크립트(입력이 같으면 건너뜀)를 돌리고, wasm을 Node에서 올려 빈 호출을 하고
// 크기 관문을 조각마다 따로 확인한다: core 600KiB·gzip 250KiB, charts 340KiB·gzip 150KiB.
// 차트는 별도 wasm(PptxCharts)이다: core에는 차트 경계가 없고, 차트 wasm은 core 경계 없이 차트만 배치한다. 사용: cd apps/mobile && node --test fixtures/dw-pptx-wasm.test.mjs
import { test, before } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { build, sizes, PARTS } from '../scripts/build-dw-pptx.mjs';
import { pptxFixtures } from './pptx-fixtures.mjs';

const app = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const gen = path.join(app, 'gen/dw-pptx');
const genCharts = path.join(app, 'gen/dw-pptx-charts');
let core;
let charts;

before(async () => {
  build();
  core = await import(pathToFileURL(path.join(gen, 'dw_pptx.js')).href);
  core.initSync({ module: readFileSync(path.join(gen, 'dw_pptx_bg.wasm')) });
  charts = await import(pathToFileURL(path.join(genCharts, 'dw_pptx_charts.js')).href);
  charts.initSync({ module: readFileSync(path.join(genCharts, 'dw_pptx_charts_bg.wasm')) });
});

test('wasm: 빈 호출이 돈다', () => {
  assert.equal(core.ping(41), 42);
  assert.equal(core.ping(0xffffffff), 0);
  assert.match(core.version(), /^\d+\.\d+\.\d+/);
});

test('wasm: 합성 PPTX는 ZIP으로, 아닌 바이트는 아니라고 본다', () => {
  assert.equal(core.looks_like_zip(pptxFixtures(['fields']).fields), true);
  assert.equal(core.looks_like_zip(new TextEncoder().encode('%PDF-1.7')), false);
});

test('wasm: 크기 관문(조각마다)', () => {
  for (const part of ['core', 'charts']) {
    const s = sizes(part);
    const { wasmMax, gzipMax } = PARTS[part];
    assert.ok(s.wasm <= wasmMax, `${part} wasm ${s.wasm}`);
    assert.ok(s.gzip <= gzipMax, `${part} gzip ${s.gzip}`);
  }
});

test('wasm: 조각이 나뉘어 있다(core엔 차트 경계가 없고, 차트 wasm엔 core 경계가 없다)', () => {
  assert.equal(typeof core.PptxDeck, 'function');
  assert.equal(core.PptxCharts, undefined);
  assert.equal(typeof charts.PptxCharts, 'function');
  assert.equal(charts.PptxDeck, undefined);
});

// 글자 폭: 글자마다 0.6em(한글 1em). 값 자체가 아니라 배치가 끝까지 도는지를 본다.
const measurer = {
  metrics: () => [12, 4],
  widths: (css, joined) => {
    const px = Number(/(\d+(?:\.\d+)?)px/.exec(css)?.[1] ?? 16);
    return Float32Array.from(joined.split('\0'), (t) => [...t].reduce((w, c) => w + (c.charCodeAt(0) > 0x2e80 ? 1 : 0.6) * px, 0));
  },
};

test('wasm: 차트가 있는 슬라이드만 차트 개수가 잡히고, 차트 wasm이 배치한다', () => {
  const decks = pptxFixtures(['charts', 'korean-text']);
  const withCharts = core.PptxDeck.open(decks.charts);
  const plain = core.PptxDeck.open(decks['korean-text']);
  for (let i = 0; i < plain.slide_count(); i++) assert.equal(plain.slide_chart_count(i), 0);
  assert.ok(withCharts.slide_count() > 0);
  for (let i = 0; i < withCharts.slide_count(); i++) {
    assert.equal(withCharts.slide_chart_count(i), 1, `slide ${i}`);
  }
  const c = charts.PptxCharts.open(decks.charts);
  const list = JSON.parse(c.layout_slide(0, measurer));
  assert.equal(list.length, 1);
  assert.ok(list[0].w > 0 && list[0].h > 0);
  assert.ok(list[0].chart.items.length > 0);
  assert.deepEqual(JSON.parse(charts.PptxCharts.open(decks['korean-text']).layout_slide(0, measurer)), []);
});
