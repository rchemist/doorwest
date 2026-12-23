// 충실도 회귀 점검(Q1): 저장소 밖 문서 모음의 HWP·HWPX를 엔진으로 열고 → 글자를 넣고 → 같은 형식으로 저장 →
// 다시 열어 쪽 수·문단 수·넣은 글자·첫 쪽 그림을 비교한다. 문서와 결과는 저장소 밖에만 둔다.
//   node apps/mobile/fixtures/fidelity.mjs <문서 폴더> <결과 폴더>
// 결과: <결과 폴더>/fidelity.tsv (파일 이름 대신 순번과 해시 앞 8자만 적는다 — 실제 문서 이름을 남기지 않는다)
// 앱이 쓰는 저장 경로(exportHwp·exportHwpx)와 같은 길을 탄다. 글자 폭은 근사값이라 쪽 나눔은 앱과 조금 다를 수 있으므로
// "저장 전후 비교"만 본다(앱 화면과의 비교가 아니다).
import { readFileSync, writeFileSync, readdirSync, statSync, mkdirSync } from 'node:fs';
import { join, extname, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';

const [srcDir, outDir] = process.argv.slice(2);
if (!srcDir || !outDir) {
  console.error('사용: node fidelity.mjs <문서 폴더> <결과 폴더>');
  process.exit(2);
}
const app = join(dirname(fileURLToPath(import.meta.url)), '..');
globalThis.measureTextWidth = (font, text) => {
  const px = Number(/(\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? 16);
  let w = 0;
  for (const ch of text) w += /[ᄀ-ᇿ㄰-㆏가-힯一-鿿]/.test(ch) ? px : px * 0.55;
  return w;
};
const rh = await import(join(app, 'vendor/rhwp-core/rhwp.js'));
await rh.default({ module_or_path: readFileSync(join(app, 'vendor/rhwp-core/rhwp_bg.wasm')) });

function walk(dir, out = []) {
  for (const n of readdirSync(dir)) {
    if (n.startsWith('_') || n.startsWith('.')) continue;
    const p = join(dir, n);
    const st = statSync(p);
    if (st.isDirectory()) walk(p, out);
    else if (/\.(hwp|hwpx)$/i.test(n)) out.push(p);
  }
  return out;
}

const MARK = '도어웨스트검사';
const paraCount = (d) => { let n = 0; for (let s = 0; s < d.getSectionCount(); s++) n += d.getParagraphCount(s); return n; };
const files = walk(srcDir).sort();
mkdirSync(outDir, { recursive: true });
const rows = [['no', 'hash8', 'ext', 'kb', 'pages', 'pages2', 'paras', 'paras2', 'mark', 'svg0', 'ms', 'result', 'error'].join('\t')];
let bad = 0;
files.forEach((f, i) => {
  const ext = extname(f).slice(1).toLowerCase();
  const bytes = readFileSync(f);
  const hash8 = createHash('sha256').update(bytes).digest('hex').slice(0, 8);
  const t0 = performance.now();
  const row = { pages: '', pages2: '', paras: '', paras2: '', mark: '', svg0: '', err: '' };
  let result = 'ok';
  try {
    const d = new rh.HwpDocument(bytes);
    row.pages = d.pageCount();
    row.paras = paraCount(d);
    // 첫 구역 마지막 문단 끝에 글자를 넣는다(표 안이 아닌 본문). 앱의 글자 넣기와 같은 API.
    const lastPara = d.getParagraphCount(0) - 1;
    const r = JSON.parse(d.insertText(0, lastPara, d.getParagraphLength(0, lastPara), MARK));
    if (r.ok === false) throw new Error(`insert: ${JSON.stringify(r)}`);
    const out = ext === 'hwpx' ? d.exportHwpx() : d.exportHwp();
    const d2 = new rh.HwpDocument(out);
    row.pages2 = d2.pageCount();
    row.paras2 = paraCount(d2);
    const lp2 = d2.getParagraphCount(0) - 1;
    row.mark = d2.getTextRange(0, lp2, 0, d2.getParagraphLength(0, lp2)).includes(MARK) ? 'yes' : 'no';
    row.svg0 = d2.renderPageSvg(0).length;
    if (row.mark !== 'yes') result = 'mark-lost';
    else if (row.paras2 !== row.paras) result = 'paras-changed';
    else if (Math.abs(row.pages2 - row.pages) > 1) result = 'pages-changed';
    else if (row.svg0 < 200) result = 'empty-render';
  } catch (e) {
    // 암호 문서는 앱도 암호를 물어 여는 길이 따로 있다. 회귀가 아니므로 건너뛴다.
    result = /비밀번호|password/i.test(String(e?.message ?? e)) ? 'skip-encrypted' : 'error';
    row.err = String(e?.message ?? e).replace(/\s+/g, ' ').slice(0, 160);
  }
  if (result !== 'ok' && !result.startsWith('skip')) bad++;
  rows.push([i + 1, hash8, ext, Math.round(bytes.length / 1024), row.pages, row.pages2, row.paras, row.paras2, row.mark, row.svg0, Math.round(performance.now() - t0), result, row.err].join('\t'));
  console.log(`${i + 1}/${files.length} ${hash8} ${ext} ${result}`);
});
writeFileSync(join(outDir, 'fidelity.tsv'), rows.join('\n') + '\n');
console.log(`\n${files.length - bad}/${files.length} ok → ${join(outDir, 'fidelity.tsv')}`);
process.exit(bad ? 1 : 0);
