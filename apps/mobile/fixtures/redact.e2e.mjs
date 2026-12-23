// PDF 가리기(pdf-redact.ts) 확인: 합성 PDF에서 번호를 찾아 쪽을 그림으로 굳히고, 결과에 원문이 남지 않는지 본다.
// 사용: cd apps/mobile && NODE_PATH=~/.cache/dw-shots/node_modules node fixtures/redact.e2e.mjs
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
const req = createRequire(import.meta.url);
const { chromium } = req('playwright-core');
const app = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { PDFDocument, StandardFonts } = await import(path.join(app, 'node_modules/pdf-lib/cjs/index.js'));
const pdfjs = await import(path.join(app, 'node_modules/pdfjs-dist/legacy/build/pdf.mjs'));
let fails = 0;
const check = (n, ok, d = '') => { if (!ok) fails++; console.log(`${ok ? 'PASS' : 'FAIL'} ${n}${d ? ` — ${d}` : ''}`); };

const doc = await PDFDocument.create();
const font = await doc.embedFont(StandardFonts.Helvetica);
const p1 = doc.addPage([400, 300]);
p1.drawText('Student RRN 900101-1234568 end', { x: 30, y: 200, size: 12, font });
p1.drawText('KB 123456-01-123456 account', { x: 30, y: 160, size: 12, font });
const p2 = doc.addPage([400, 300]);
p2.drawText('Page two has no numbers, phone 010-1234-5678', { x: 30, y: 200, size: 12, font });
const src = Buffer.from(await doc.save()).toString('base64');

const port = 14000 + Math.floor(Math.random() * 1000);
const vite = spawn(path.join(app, 'node_modules/.bin/vite'), ['--port', String(port), '--strictPort', '--host', '127.0.0.1'], { cwd: app, stdio: 'ignore' });
const browser = await chromium.launch({ channel: 'chrome', headless: true });
try {
  const page = await browser.newPage();
  let ok = false;
  for (let i = 0; i < 60 && !ok; i++) {
    try { await page.goto(`http://127.0.0.1:${port}/fixtures/redact-harness.html`); await page.waitForFunction('window.ready', null, { timeout: 3000 }); ok = true; } catch { await new Promise((r) => setTimeout(r, 500)); }
  }
  const r = await page.evaluate((b) => window.run(b), src);
  check('번호 있는 쪽만 찾는다', r.pages.length === 1 && r.pages[0].page === 1, JSON.stringify(r.pages));
  check('주민·계좌 두 건', r.pages[0]?.kinds.includes('rrn') && r.pages[0]?.kinds.includes('account'));
  check('쪽 수 그대로', r.numPages === 2);
  check('가린 자리가 검다', r.dark.length > 0 && r.dark.every((v) => v < 60), r.dark.join(','));
  const out = new Uint8Array(Buffer.from(r.out, 'base64'));
  const d = await pdfjs.getDocument({ data: out.slice(), useSystemFonts: true }).promise;
  const text = async (n) => (await (await d.getPage(n)).getTextContent()).items.map((i) => i.str).join('');
  const t1 = await text(1), t2 = await text(2);
  check('가린 쪽에 글자층이 없다', t1.trim() === '', `len=${t1.length}`);
  check('다른 쪽은 글자 그대로', t2.includes('010-1234-5678'));
} finally { await browser.close(); vite.kill(); }
console.log(fails ? `${fails} FAILED` : 'ALL PASSED');
process.exit(fails ? 1 : 0);
