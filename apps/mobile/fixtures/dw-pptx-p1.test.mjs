// dw-pptx P1(패키지·모델·저장) wasm 시험: 합성 덱을 열어 글자·자리·저장·고치기를 확인한다.
// 사용: cd apps/mobile && node --test fixtures/dw-pptx-p1.test.mjs
import { test, before } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';
import { build } from '../scripts/build-dw-pptx.mjs';
import { pptxFixtures } from './pptx-fixtures.mjs';

const app = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const gen = path.join(app, 'gen/dw-pptx');
const require = createRequire(import.meta.url);
const { unzipSync } = require(path.join(app, 'node_modules/fflate'));
let core;
let decks;

before(async () => {
  build({ parts: ['core'] });
  core = await import(pathToFileURL(path.join(gen, 'dw_pptx.js')).href);
  core.initSync({ module: readFileSync(path.join(gen, 'dw_pptx_bg.wasm')) });
  decks = pptxFixtures(['placeholders-inherit', 'korean-text', 'tables', 'altcontent-unknown', 'fields', 'prefix-variant']);
});

const same = (a, b) => a.length === b.length && Buffer.compare(Buffer.from(a), Buffer.from(b)) === 0;
const parts = (bytes) => unzipSync(bytes);

test('wasm P1: 안 고친 덱은 같은 바이트로 저장된다', () => {
  for (const [name, bytes] of Object.entries(decks)) {
    const d = core.PptxDeck.open(bytes);
    assert.ok(d.slide_count() >= 1, name);
    assert.equal(d.is_dirty(), false);
    assert.ok(same(d.save(), bytes), name);
    d.free();
  }
});

test('wasm P1: 한 문단을 고치면 그 슬라이드 파트만 달라진다', () => {
  for (const name of ['korean-text', 'placeholders-inherit', 'tables', 'altcontent-unknown', 'prefix-variant']) {
    const src = decks[name];
    const d = core.PptxDeck.open(src);
    let done = false;
    for (let i = 0; i < d.slide_count() && !done; i++) {
      const spot = JSON.parse(d.spots(i)).find((s) => !s.locked && s.text);
      if (!spot) continue;
      assert.equal(d.set_text(spot.id, '고친 글 & <확인>'), i);
      const out = d.save();
      const a = parts(src), b = parts(out);
      assert.deepEqual(Object.keys(a), Object.keys(b));
      const diff = Object.keys(a).filter((k) => !same(a[k], b[k]));
      assert.equal(diff.length, 1, `${name}: ${diff}`);
      assert.match(diff[0], /^ppt\/slides\/slide\d+\.xml$/);
      const d2 = core.PptxDeck.open(out);
      assert.ok(JSON.parse(d2.spots(i)).some((s) => s.text === '고친 글 & <확인>'));
      d2.free();
      done = true;
    }
    assert.ok(done, name);
    d.free();
  }
});

test('wasm P1: 필드가 든 문단은 잠긴다', () => {
  const d = core.PptxDeck.open(decks.fields);
  const locked = [];
  for (let i = 0; i < d.slide_count(); i++) locked.push(...JSON.parse(d.spots(i)).filter((s) => s.locked));
  assert.ok(locked.length >= 1);
  assert.throws(() => d.set_text(locked[0].id, 'x'), /locked/);
  assert.equal(d.is_dirty(), false);
  d.free();
});

test('wasm P1: 모두 바꾸기·commit·글자 집합', () => {
  const d = core.PptxDeck.open(decks['korean-text']);
  const text = JSON.parse(d.slide_text(0));
  assert.ok(text.length > 0);
  const word = text.join(' ').match(/[가-힣]{2}/)[0];
  const r = Array.from(d.replace_all(word, '치환', false));
  assert.ok(r[0] >= 1 && r.length >= 2);
  const saved = d.save();
  d.commit();
  assert.equal(d.is_dirty(), false);
  assert.ok(same(d.save(), saved));
  assert.ok(d.charset().includes('치'));
  d.free();
});

test('wasm P1: 열 수 없는 바이트는 예외', () => {
  assert.throws(() => core.PptxDeck.open(new TextEncoder().encode('not a zip')));
});
