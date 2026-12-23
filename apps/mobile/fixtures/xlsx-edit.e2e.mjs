// xlsx 고치기 되돌리기(office-xlsx-edit.ts undoText) 확인: 수식 칸을 값으로 고친 뒤 되돌리면 수식과 캐시 값이 돌아온다.
// 사용: cd apps/mobile && NODE_PATH=~/.cache/dw-shots/node_modules node fixtures/xlsx-edit.e2e.mjs
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { formulaXlsx } from './ooxml-fixtures.mjs';
const req = createRequire(import.meta.url);
const { chromium } = req('playwright-core');
const app = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { unzipSync, strFromU8 } = req(path.join(app, 'node_modules/fflate'));
let fails = 0;
const check = (n, ok, d = '') => { if (!ok) fails++; console.log(`${ok ? 'PASS' : 'FAIL'} ${n}${d ? ` — ${d}` : ''}`); };
const sheetOf = (b64) => strFromU8(unzipSync(new Uint8Array(Buffer.from(b64, 'base64')))['xl/worksheets/sheet1.xml']);

const port = 16000 + Math.floor(Math.random() * 1000);
const vite = spawn(path.join(app, 'node_modules/.bin/vite'), ['--port', String(port), '--strictPort', '--host', '127.0.0.1'], { cwd: app, stdio: 'ignore' });
const browser = await chromium.launch({ channel: 'chrome', headless: true });
try {
  const page = await browser.newPage();
  let ok = false;
  for (let i = 0; i < 60 && !ok; i++) {
    try { await page.goto(`http://127.0.0.1:${port}/fixtures/xlsx-edit-harness.html`); await page.waitForFunction('window.ready', null, { timeout: 3000 }); ok = true; } catch { await new Promise((r) => setTimeout(r, 500)); }
  }
  const run = (steps) => page.evaluate(([b, s]) => window.run(b, s), [Buffer.from(formulaXlsx()).toString('base64'), steps]);

  const edited = sheetOf(await run([['set', '0:0:2', '99']]));
  check('기준: 수식 칸을 고치면 값으로 바뀐다', !edited.includes('<f>A1*3</f>') && edited.includes('<v>99</v>'), edited.match(/<c r="C1"[^]*?<\/c>/)?.[0] ?? '');

  const undone = sheetOf(await run([['set', '0:0:2', '99'], ['undo', '0:0:2', '30']]));
  const c1 = undone.match(/<c r="C1"[^]*?<\/c>/)?.[0] ?? '';
  const d1 = undone.match(/<c r="D1"[^]*?<\/c>/)?.[0] ?? '';
  check('되돌리기: 수식 A1*3과 캐시 값 30이 돌아온다', /<f>A1\*3<\/f>/.test(c1) && /<v>30<\/v>/.test(c1) && !c1.includes('inlineStr'), c1);
  check('되돌리기: 기대는 칸 D1도 수식·값 31', /<f>C1\+1<\/f>/.test(d1) && /<v>31<\/v>/.test(d1), d1);

  const redo = sheetOf(await run([['set', '0:0:2', '99'], ['undo', '0:0:2', '30'], ['set', '0:0:2', '99']]));
  check('다시 하기: 다시 값 99', !redo.includes('<f>A1*3</f>') && /<c r="C1"[^]*?<v>99<\/v>/.test(redo));
} finally { await browser.close(); vite.kill(); }
console.log(fails ? `${fails} FAILED` : 'ALL PASSED');
process.exit(fails ? 1 : 0);
