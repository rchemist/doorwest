// 합성 PDF에 한글로 채우고 서명·글상자를 놓아 저장한 뒤, PDF.js(와 있으면 poppler)로 다시 읽는다.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

// 앱 코드는 번들러 규칙(확장자 없는 import)으로 적혀 있다.
registerHooks({
  resolve(specifier, context, next) {
    if (/^\.\.?\//.test(specifier) && !/\.(ts|mjs|js|json)$/.test(specifier)) {
      const url = new URL(`${specifier}.ts`, context.parentURL);
      if (existsSync(fileURLToPath(url))) return { url: url.href, shortCircuit: true };
    }
    return next(specifier, context);
  },
});

const { buildPdf } = await import('../src/pdf/pdf-save.ts');
const { PdfHistory } = await import('../src/pdf/pdf-doc.ts');
const { PDFDocument, StandardFonts, degrees, rgb } = await import('pdf-lib');
const pdfjs = await import('pdfjs-dist/legacy/build/pdf.mjs');

const fonts = fileURLToPath(new URL('../../mobile/src/fonts/', import.meta.url));
const font = async (kind) => new Uint8Array(readFileSync(join(fonts, `NotoSans${kind.toUpperCase()}-Form.woff`)));

/** w×h 단색(파랑) PNG — 서명 그림 대신. */
function png(w, h) {
  const table = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (b) => (b.reduce((c, x) => table[(c ^ x) & 255] ^ (c >>> 8), 0xffffffff) ^ 0xffffffff) >>> 0;
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc(body), body.length + 4);
    return out;
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  head.set([8, 2, 0, 0, 0], 8);
  const row = Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: w }, () => [20, 40, 220]).flat())]);
  const data = deflateSync(Buffer.concat(Array.from({ length: h }, () => row)));
  return new Uint8Array(Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', data), chunk('IEND', Buffer.alloc(0))]));
}
const sign = { bytes: png(90, 30), wPx: 90, hPx: 30 };

async function synthetic({ pages = 1, fields = false, rotate = 0, scanned = false } = {}) {
  const doc = await PDFDocument.create();
  const helv = await doc.embedFont(StandardFonts.Helvetica);
  for (let i = 0; i < pages; i++) {
    const page = doc.addPage([595, 842]);
    if (rotate) page.setRotation(degrees(rotate));
    if (scanned) page.drawImage(await doc.embedPng(png(200, 100)), { x: 50, y: 500, width: 400, height: 200 });
    else page.drawText(`Synthetic form page ${i + 1}`, { x: 60, y: 780, size: 14, font: helv, color: rgb(0, 0, 0) });
  }
  if (fields) {
    const form = doc.getForm();
    const first = doc.getPage(0);
    form.createTextField('name').addToPage(first, { x: 150, y: 700, width: 200, height: 24 });
    form.createCheckBox('agree').addToPage(first, { x: 150, y: 650, width: 18, height: 18 });
    const radio = form.createRadioGroup('choice');
    radio.addOptionToPage('A', first, { x: 150, y: 610, width: 18, height: 18 });
    radio.addOptionToPage('B', first, { x: 200, y: 610, width: 18, height: 18 });
  }
  return doc.save();
}

const open = async (bytes, password) => {
  const task = pdfjs.getDocument({ data: bytes.slice(), password, verbosity: 0 });
  return { pdf: await task.promise, close: () => task.destroy() };
};

async function save(base, history, password) {
  const src = await open(base, password);
  try {
    return await buildPdf({
      base,
      password,
      state: history.state,
      kinds: new Map([['name', 'text'], ['agree', 'check'], ['choice', 'radio']]),
      page: async (i) => {
        const p = await src.pdf.getPage(i + 1);
        return { rotate: p.rotate, viewport: p.getViewport({ scale: 1 }) };
      },
      font,
      locale: 'ko',
    });
  } finally {
    await src.close();
  }
}

/** 화면 좌표 (100,200)에 서명(90×30), (100,300)에 한글 글상자. */
function edit(page = 0) {
  const h = new PdfHistory();
  h.add({ kind: 'sign', page, x: 100, y: 200, w: 90, h: 30, sign });
  h.add({ kind: 'text', page, x: 100, y: 300, size: 14, text: '서울특별시 합성 주소' });
  return h;
}

/** 다시 연 문서에서 글상자와 서명 그림이 화면의 같은 자리에 있는지. */
async function check(bytes, page = 0, password) {
  const { pdf, close } = await open(bytes, password);
  try {
    const p = await pdf.getPage(page + 1);
    const vp = p.getViewport({ scale: 1 });
    const items = (await p.getTextContent()).items;
    const text = items.find((it) => it.str.includes('합성'));
    assert.ok(text, 'text box is in the page content');
    const start = items.find((it) => it.str.includes('서울'));
    const [x, y] = vp.convertToViewportPoint(start.transform[4], start.transform[5]);
    assert.ok(Math.abs(x - 100) < 1 && Math.abs(y - (300 + 14 * 0.85)) < 1, `text at ${x},${y}`);
    const ops = await p.getOperatorList();
    // 그림의 변환 행렬로 서명의 화면 상자를 구한다.
    let m = [1, 0, 0, 1, 0, 0];
    const stack = [];
    const boxes = [];
    for (let i = 0; i < ops.fnArray.length; i++) {
      const fn = ops.fnArray[i];
      if (fn === pdfjs.OPS.save) stack.push(m);
      else if (fn === pdfjs.OPS.restore) m = stack.pop();
      else if (fn === pdfjs.OPS.transform) m = pdfjs.Util.transform(m, ops.argsArray[i]);
      else if (fn === pdfjs.OPS.paintImageXObject) {
        const pts = [[0, 0], [1, 0], [0, 1], [1, 1]].map(([u, v]) => vp.convertToViewportPoint(m[0] * u + m[2] * v + m[4], m[1] * u + m[3] * v + m[5]));
        const xs = pts.map((q) => q[0]);
        const ys = pts.map((q) => q[1]);
        boxes.push([Math.min(...xs), Math.min(...ys), Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys)].map(Math.round));
      }
    }
    assert.ok(boxes.some((b) => String(b) === '100,200,90,30'), `signature box: ${JSON.stringify(boxes)}`);
  } finally {
    await close();
  }
}

const values = async (bytes, password) => {
  const { pdf, close } = await open(bytes, password);
  try {
    const notes = await (await pdf.getPage(1)).getAnnotations();
    return Object.fromEntries(notes.filter((a) => a.subtype === 'Widget' && (a.fieldValue !== 'Off' || a.checkBox)).map((a) => [a.fieldName, a.fieldValue]));
  } finally {
    await close();
  }
};

test('fields filled in Korean, signed, saved, reopened', async () => {
  const base = await synthetic({ fields: true });
  const h = edit();
  h.setValues([
    { name: 'name', value: '홍길동', original: '' },
    { name: 'agree', value: true, original: false },
    { name: 'choice', value: '1', original: 'Off' },
  ]);
  const res = await save(base, h);
  assert.deepEqual(res.failed, []);
  assert.deepEqual(res.missingChars, []);
  const v = await values(res.bytes);
  assert.equal(v.name, '홍길동');
  assert.notEqual(v.agree, 'Off');
  assert.equal(v.choice, 'B'); // 화면이 준 켜짐 상태 '1'이 보내기 값 B로 적힌다
  await check(res.bytes);
  poppler(res.bytes, ['홍길동', '합성']);
});

test('a PDF without fields keeps text and signature in place, also on a rotated page', async () => {
  for (const rotate of [0, 90, 180, 270]) {
    const res = await save(await synthetic({ rotate }), edit());
    await check(res.bytes);
    if (rotate === 90) poppler(res.bytes, ['합성']);
  }
});

test('a scanned (image only) page takes text and signature', async () => {
  const res = await save(await synthetic({ scanned: true }), edit());
  await check(res.bytes);
});

test('page 200 of a 200-page PDF', async () => {
  const res = await save(await synthetic({ pages: 200 }), edit(199));
  await check(res.bytes, 199);
  const { pdf, close } = await open(res.bytes);
  assert.equal(pdf.numPages, 200);
  await close();
});

test('a password PDF stays locked with the same password', async () => {
  const { relockPdf } = await import('../../mobile/src/pdf-lock.ts');
  const base = await relockPdf(await synthetic({ fields: true }), 'synthetic-pass');
  const h = edit();
  h.setValues([{ name: 'name', value: '홍길동', original: '' }]);
  const res = await save(base, h, 'synthetic-pass');
  await assert.rejects(open(res.bytes), { name: 'PasswordException' });
  assert.equal((await values(res.bytes, 'synthetic-pass')).name, '홍길동');
  await check(res.bytes, 0, 'synthetic-pass');
});

/** poppler(두 번째 렌더러)가 있으면 글자를 뽑고 그려 본다. */
function poppler(bytes, words) {
  const dir = mkdtempSync(join(tmpdir(), 'dw-pdf-'));
  try {
    const file = join(dir, 'out.pdf');
    writeFileSync(file, bytes);
    let text;
    try {
      text = execFileSync('pdftotext', [file, '-'], { encoding: 'utf8' });
    } catch (e) {
      if (e.code === 'ENOENT') return;
      throw e;
    }
    for (const w of words) assert.ok(text.includes(w), `poppler reads ${w}: ${text}`);
    execFileSync('pdftoppm', ['-r', '40', '-png', file, join(dir, 'page')]);
    if (process.env.DW_PDF_OUT) writeFileSync(join(process.env.DW_PDF_OUT, `${words[0]}-${bytes.length}.pdf`), bytes);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
