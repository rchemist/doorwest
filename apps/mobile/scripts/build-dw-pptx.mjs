// crates/dw-pptx(Rust PPTX 엔진)를 wasm 두 개로 빌드한다(생성물, 커밋 안 함).
//   core   → apps/mobile/gen/dw-pptx/         feature "wasm"         (차트 없음. 항상 불러온다)
//   charts → apps/mobile/gen/dw-pptx-charts/  feature "wasm-charts"  (차트 해석·배치. 슬라이드에 차트가 있을 때만 늦게 불러온다)
// package.json의 predev·prebuild가 부른다. 입력(크레이트 소스·Cargo.toml/lock·이 스크립트·rustc 판)의 해시가
// 지난 빌드와 같고 결과 파일이 있으면 다시 빌드하지 않는다. 빌드 뒤 크기 관문(조각마다 따로):
// core wasm 600KiB·gzip 250KiB, charts wasm 은 CHARTS 한도. 넘으면 실패한다.
// 사용: node scripts/build-dw-pptx.mjs [--force]      DW_SKIP_WASM=1 이면 건너뛴다(Rust 도구가 없는 환경).
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const WASM_MAX = 600 * 1024;
export const GZIP_MAX = 250 * 1024;
export const CHARTS_WASM_MAX = 340 * 1024;
export const CHARTS_GZIP_MAX = 150 * 1024;

/** 조각 정의. dir은 gen/ 아래 폴더, name은 wasm-bindgen 출력 이름. */
export const PARTS = {
  core: { dir: 'dw-pptx', name: 'dw_pptx', feature: 'wasm', wasmMax: WASM_MAX, gzipMax: GZIP_MAX },
  charts: { dir: 'dw-pptx-charts', name: 'dw_pptx_charts', feature: 'wasm-charts', wasmMax: CHARTS_WASM_MAX, gzipMax: CHARTS_GZIP_MAX },
};

const here = path.dirname(fileURLToPath(import.meta.url));
const app = path.resolve(here, '..');
const crate = path.resolve(app, '../../crates/dw-pptx');
export const genDir = (part) => path.join(app, 'gen', PARTS[part].dir);
export const wasmPath = (part) => path.join(genDir(part), `${PARTS[part].name}_bg.wasm`);
const env = { ...process.env, PATH: `${process.env.HOME}/.cargo/bin:${process.env.PATH}` };

function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(dir, e.name);
    return e.isDirectory() ? (e.name === 'target' ? [] : walk(p)) : [p];
  }).sort();
}

function inputHash(part) {
  const h = createHash('sha256');
  const files = [path.join(crate, 'Cargo.toml'), path.join(crate, 'Cargo.lock'), ...walk(path.join(crate, 'src')), fileURLToPath(import.meta.url)];
  for (const f of files) if (existsSync(f)) { h.update(path.relative(crate, f)); h.update(readFileSync(f)); }
  h.update(`${part}:${PARTS[part].feature}`);
  h.update(execFileSync('rustc', ['--version'], { env, encoding: 'utf8' }));
  return h.digest('hex');
}

export function sizes(part = 'core') {
  const raw = readFileSync(wasmPath(part));
  return { wasm: raw.length, gzip: gzipSync(raw, { level: 9 }).length };
}

export function sizeGate(part = 'core') {
  const s = sizes(part);
  const { wasmMax, gzipMax } = PARTS[part];
  const kb = (n) => `${(n / 1024).toFixed(1)}KiB`;
  console.log(`dw-pptx ${part} wasm ${kb(s.wasm)} (limit ${kb(wasmMax)}), gzip ${kb(s.gzip)} (limit ${kb(gzipMax)})`);
  if (s.wasm > wasmMax || s.gzip > gzipMax) throw new Error(`dw-pptx ${part} wasm size budget exceeded`);
  return s;
}

function buildPart(part, force) {
  const { feature, name } = PARTS[part];
  const out = genDir(part);
  const stamp = path.join(out, '.input-hash');
  const hash = inputHash(part);
  if (!force && existsSync(wasmPath(part)) && existsSync(stamp) && readFileSync(stamp, 'utf8') === hash) {
    console.log(`dw-pptx ${part}: up to date`);
    sizeGate(part);
    return false;
  }
  mkdirSync(out, { recursive: true });
  console.log(`dw-pptx ${part}: building wasm…`);
  execFileSync('wasm-pack', ['build', '--target', 'web', '--release', '--no-pack', '--out-dir', out, '--out-name', name, '--', '--no-default-features', '--features', feature], { cwd: crate, env, stdio: 'inherit' });
  sizeGate(part);
  writeFileSync(stamp, hash);
  return true;
}

/** parts: 빌드할 조각(기본 둘 다). 시험은 필요한 조각만 부른다. */
export function build({ force = false, parts = ['core', 'charts'] } = {}) {
  if (process.env.DW_SKIP_WASM === '1') { console.log('dw-pptx: DW_SKIP_WASM=1, skipped'); return false; }
  try { execFileSync('wasm-pack', ['--version'], { env, stdio: 'ignore' }); } catch {
    throw new Error('wasm-pack not found. Install: cargo install wasm-pack, and rustup target add wasm32-unknown-unknown (or set DW_SKIP_WASM=1).');
  }
  return parts.map((p) => buildPart(p, force)).some(Boolean);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  try { build({ force: process.argv.includes('--force') }); } catch (e) { console.error(String(e.message ?? e)); process.exit(1); }
}
