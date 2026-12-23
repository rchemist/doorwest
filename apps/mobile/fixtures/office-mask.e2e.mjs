// Office 가린 사본(office-mask.ts) 확인: 합성 DOCX·XLSX·PPTX에서 번호를 찾아 가리고, 결과 ZIP에 원문이 남지 않는지 본다.
// 사용: cd apps/mobile && NODE_PATH=~/.cache/dw-shots/node_modules node fixtures/office-mask.e2e.mjs
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { piiDocx, piiPptx, piiXlsx } from './ooxml-fixtures.mjs';
const req = createRequire(import.meta.url);
const { chromium } = req('playwright-core');
const app = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { unzipSync, strFromU8 } = req(path.join(app, 'node_modules/fflate'));
let fails = 0;
const check = (n, ok, d = '') => { if (!ok) fails++; console.log(`${ok ? 'PASS' : 'FAIL'} ${n}${d ? ` — ${d}` : ''}`); };
const allText = (b64) => Object.values(unzipSync(new Uint8Array(Buffer.from(b64, 'base64')))).map((u) => strFromU8(u)).join('\n');

const port = 15000 + Math.floor(Math.random() * 1000);
const vite = spawn(path.join(app, 'node_modules/.bin/vite'), ['--port', String(port), '--strictPort', '--host', '127.0.0.1'], { cwd: app, stdio: 'ignore' });
const browser = await chromium.launch({ channel: 'chrome', headless: true });
try {
  const page = await browser.newPage();
  let ok = false;
  for (let i = 0; i < 60 && !ok; i++) {
    try { await page.goto(`http://127.0.0.1:${port}/fixtures/office-mask-harness.html`); await page.waitForFunction('window.ready', null, { timeout: 3000 }); ok = true; } catch { await new Promise((r) => setTimeout(r, 500)); }
  }
  const run = (bytes, kind) => page.evaluate(([b, k]) => window.run(b, k), [Buffer.from(bytes).toString('base64'), kind]);

  const d = await run(piiDocx(), 'DOCX');
  check('DOCX: 쪼개진 run의 주민번호·계좌 두 건', d.total === 2 && d.kinds.includes('rrn') && d.kinds.includes('account'), JSON.stringify(d.kinds));
  const dt = d.out ? allText(d.out) : '';
  check('DOCX: 원문 없음·가린 모양·전화 그대로', !!d.out && !dt.includes('1234568') && !dt.includes('123456-01') && dt.includes('1******') && dt.includes('010-1234-5678'));
  check('DOCX: 받은 바이트는 그대로', d.untouched);

  const x = await run(piiXlsx(), 'XLSX');
  check('XLSX: 공유 문자열·숫자 칸·inlineStr 세 건', x.total === 3, `total=${x.total}`);
  const xt = x.out ? allText(x.out) : '';
  check('XLSX: 원문 없음', !!x.out && !xt.includes('1234568') && !xt.includes('9001011234568') && !xt.includes('456789'));
  check('XLSX: 숫자 칸이 가린 글자 칸으로', /<c r="A2" t="inlineStr"><is><t>9001011\*{6}<\/t><\/is><\/c>/.test(xt), xt.match(/<c r="A2"[^]*?<\/c>/)?.[0]?.replace(/\d{7,}/g, '#') ?? '');
  check('XLSX: 다른 숫자 칸 그대로', xt.includes('<c r="C2"><v>42</v></c>'));

  const p = await run(piiPptx(), 'PPTX');
  check('PPTX: 슬라이드 주민번호·노트 여권', p.total === 2 && p.kinds.includes('passport'), JSON.stringify(p.kinds));
  const pt = p.out ? allText(p.out) : '';
  check('PPTX: 원문 없음', !!p.out && !pt.includes('1234568') && !pt.includes('M12345678'));
} finally { await browser.close(); vite.kill(); }
console.log(fails ? `${fails} FAILED` : 'ALL PASSED');
process.exit(fails ? 1 : 0);
