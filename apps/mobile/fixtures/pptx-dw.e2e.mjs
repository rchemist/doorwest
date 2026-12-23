// PPTX 엔진(office-pptx.ts)의 화면 계약 시험: 합성 덱을 열어 찾기·인쇄·자리(hit)·고치기·모두 바꾸기·저장·차트 wasm 지연 로딩을
// 단계별로 돌려 본다. 개발 서버(vite)와 헤드리스 Chrome을 쓴다.
// 사용: cd apps/mobile && NODE_PATH=~/.cache/dw-shots/node_modules node fixtures/pptx-dw.e2e.mjs
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { pptxFixtures } from './pptx-fixtures.mjs';
const req = createRequire(import.meta.url);
const { chromium } = req('playwright-core');
const app = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { unzipSync, strFromU8 } = req(path.join(app, 'node_modules/fflate'));
let fails = 0;
const check = (n, ok, d = '') => { if (!ok) fails++; console.log(`${ok ? 'PASS' : 'FAIL'} ${n}${d ? ` — ${d}` : ''}`); };
const unzip = (b) => unzipSync(b);
const slidesOf = (z) => Object.keys(z).filter((k) => /^ppt\/slides\/slide\d+\.xml$/.test(k));
const textsOf = (z) => slidesOf(z).flatMap((k) => [...strFromU8(z[k]).matchAll(/<a:t>([^<]*)<\/a:t>/g)].map((m) => m[1]));
const center = (r) => [r.x + r.w / 2, r.y + r.h / 2];

const port = 16000 + Math.floor(Math.random() * 1000);
const vite = spawn(path.join(app, 'node_modules/.bin/vite'), ['--port', String(port), '--strictPort', '--host', '127.0.0.1'], { cwd: app, stdio: 'ignore' });
const browser = await chromium.launch({ channel: 'chrome', headless: true });
const decks = pptxFixtures(['tables', 'korean-text', 'altcontent-unknown', 'charts', 'bullets-numbering']);
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  page.on('pageerror', (e) => console.log(`pageerror ${e.message}`));
  let ok = false;
  for (let i = 0; i < 80 && !ok; i++) {
    try { await page.goto(`http://127.0.0.1:${port}/fixtures/pptx-dw-harness.html`); await page.waitForFunction('window.ready', null, { timeout: 4000 }); ok = true; } catch { await new Promise((r) => setTimeout(r, 500)); }
  }
  check('하니스가 뜬다', ok);
  const run = (deck, steps) => page.evaluate(([b, s]) => window.run(b, s), [Buffer.from(decks[deck]).toString('base64'), steps]);
  const bytesOf = (b64) => new Uint8Array(Buffer.from(b64, 'base64'));

  // ── 찾기·인쇄·자리 ──
  const reads = {
    tables: { q: ['실적', '구분', '병합'], at: [0, 1] },
    'korean-text': { q: ['도어웨스트', '어절', '정렬 문단'], at: [0] },
    'altcontent-unknown': { q: ['고치기', 'extLst'], at: [0] },
    'bullets-numbering': { q: ['항목', '글머리'], at: [0] },
  };
  for (const [deck, { q, at }] of Object.entries(reads)) {
    const r = await run(deck, [...q.map((x) => ['search', x]), ['search', '없는낱말'], ['print'], ['ink', 0]]);
    check(`${deck}: 쪽이 있다`, r.pages >= 1, String(r.pages));
    q.forEach((x, i) => {
      const hits = r.steps[i];
      check(`${deck}: 찾기 "${x}"가 찾힌다`, hits.length > 0 && hits.every((h) => h.rects.length > 0 && h.page >= 0 && h.page < r.pages), String(hits.length));
      check(`${deck}: 찾기 "${x}" 사각형이 쪽 안`, hits.every((h) => h.rects.every((c) => c.w > 0 && c.h > 0 && c.x >= 0 && c.y >= 0)), JSON.stringify(hits[0]?.rects[0]));
    });
    check(`${deck}: 없는 낱말은 안 찾힌다`, r.steps[q.length].length === 0);
    const pr = r.steps[q.length + 1];
    check(`${deck}: 인쇄 쪽 수`, pr.length === r.pages, `${pr.length} / ${r.pages}`);
    check(`${deck}: 인쇄는 2배 PNG`, pr.every((p) => p.nw === Math.round(Number(p.w) * 2) && p.nh === Math.round(Number(p.h) * 2)), JSON.stringify(pr[0]));
    check(`${deck}: 첫 쪽이 그려졌다`, r.steps[q.length + 2] > 500, String(r.steps[q.length + 2]));
    // 찾은 곳의 가운데를 눌러 본다: 그 낱말이 든 자리가 나온다.
    const firstHit = r.steps[0][0];
    if (firstHit && at.includes(firstHit.page)) {
      const [x, y] = center(firstHit.rects[0]);
      const h = (await run(deck, [['hit', firstHit.page, x, y]])).steps[0];
      check(`${deck}: 자리 hit이 찾은 낱말을 품는다`, !!h && h.text.includes(q[0]), JSON.stringify(h));
      check(`${deck}: 자리 사각형이 누른 곳을 품는다`, !!h && x >= h.rect.x - 2 && x <= h.rect.x + h.rect.w + 2 && y >= h.rect.y - 2 && y <= h.rect.y + h.rect.h + 2, JSON.stringify([h?.rect, x, y]));
    }
    const empty = await run(deck, [['hit', 0, 2, 2]]);
    check(`${deck}: 빈 곳은 자리가 아니다`, empty.steps[0] === null, JSON.stringify(empty.steps[0]));
  }

  // ── 고치기·저장 ──
  // 표의 '구분'(rowSpan)·'1분기'(gridSpan)는 병합의 첫 칸이다: 자리가 되고 저장된다.
  const edits = [['tables', ['실적', '실적 수정']], ['tables', ['구분', '분류']], ['tables', ['1분기', '분기']], ['korean-text', ['도어웨스트', '두웨스트']], ['altcontent-unknown', ['고치기', '수정하기']]];
  for (const [deck, [word, repl]] of edits) {
    const found = (await run(deck, [['search', word]])).steps[0][0];
    const [x, y] = center(found.rects[0]);
    const orig = unzip(decks[deck]);
    // 자리 글자 전체를 새 글자로 바꾼다(문단 하나·표 칸 하나).
    const spot = (await run(deck, [['hit', found.page, x, y]])).steps[0];
    const next = spot.text.replace(word, repl);
    const r = await run(deck, [['set', found.page, x, y, next], ['search', repl], ['save']]);
    const saved = unzip(bytesOf(r.steps[2]));
    check(`${deck}/${word}: 고친 글자가 다시 그려져 찾힌다`, r.steps[1].some((h) => h.page === found.page));
    check(`${deck}/${word}: 저장본에 새 글자`, textsOf(saved).includes(next), next.slice(0, 30));
    const changed = Object.keys(orig).filter((k) => !saved[k] || strFromU8(saved[k]) !== strFromU8(orig[k]));
    check(`${deck}/${word}: 바뀐 파트는 그 슬라이드 하나`, changed.length === 1 && /^ppt\/slides\/slide\d+\.xml$/.test(changed[0]), changed.join(','));
    check(`${deck}/${word}: 파트 목록이 같다`, Object.keys(orig).sort().join() === Object.keys(saved).sort().join());
  }
  // 안 고친 덱을 저장하면 원본 바이트 그대로 돌려준다.
  const keep = await run('altcontent-unknown', [['save']]);
  check('altcontent-unknown: 안 고친 저장 = 원본 바이트', Buffer.from(keep.steps[0], 'base64').equals(Buffer.from(decks['altcontent-unknown'])));
  // 모두 바꾸기
  for (const [deck, [from, to]] of [['tables', ['실적', '결과']], ['korean-text', ['어절', '단어']]]) {
    const before = (await run(deck, [['search', from]])).steps[0].length;
    const r = await run(deck, [['replaceAll', from, to], ['search', to], ['search', from], ['save']]);
    check(`${deck}: 모두 바꾸기 개수`, r.steps[0] > 0 && r.steps[0] === before, `${r.steps[0]} / ${before}`);
    check(`${deck}: 바꾼 뒤 새 낱말이 찾히고 옛 낱말은 없다`, r.steps[1].length > 0 && r.steps[2].length === 0, `${r.steps[1].length} / ${r.steps[2].length}`);
    const t = textsOf(unzip(bytesOf(r.steps[3]))).join('');
    check(`${deck}: 모두 바꾼 저장본에 새 낱말만`, t.includes(to) && !t.includes(from), String(t.length));
  }

  // ── 차트: 차트가 있는 덱에서만 차트 wasm을 부른다 ──
  // (같은 쪽에서 차례로 부르므로, 차트 없는 덱을 먼저 본다)
  const nc = await run('korean-text', [['ink', 0], ['chartWasm']]);
  check('korean-text: 차트 없는 덱은 차트 wasm을 부르지 않는다', nc.steps[1] === false);
  const ch = await run('charts', [['ink', 0], ['chartWasm']]);
  check('charts: 차트 슬라이드가 그려진다', ch.steps[0] > 2000, String(ch.steps[0]));
  check('charts: 차트 wasm을 불렀다', ch.steps[1] === true);
} finally { await browser.close(); vite.kill(); }
console.log(fails ? `${fails} FAILED` : 'ALL PASSED');
process.exit(fails ? 1 : 0);
