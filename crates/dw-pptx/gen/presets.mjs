// ECMA-376 1부 부록 presetShapeDefinitions.xml → src/geom/presets_gen.rs(프리셋 도형 표, 바이트코드).
// 손으로 옮기지 않는다. 표는 생성 결과만 저장소에 두고 원본 XML은 두지 않는다.
//   사용: node gen/presets.mjs <presetShapeDefinitions.xml | DrawingMLGeometries.zip> [보충 xml ...]
//        보충 xml(upArrow.xml = 원본에 없음, moon.xml = 원본 guide 오타 정정)은 같은 이름의 앞 정의를 대신한다. 출력 파일 머리에 각 원본의 sha256(바이트 그대로)을 적는다.
// 바이트코드(모두 little-endian):
//   좌표계    path의 w·h가 0이 아니면 그 path의 내장 변수(w, h, hc, ss …)와 경로점은 그 크기 안의 값이고
//             도형 상자로 w/가로, h/세로 배 늘린다(moon·cloud 21600/43200). w·h가 없으면(0) 도형 상자 단위(EMU)다.
//             프리셋 안에서 두 좌표계가 섞일 수 있다(cloudCallout: 구름은 43200, 꼬리는 상자 단위).
//             연결점·글자 사각형은 도형 상자 단위다.
//   피연산자  0x00..0x7B 변수 칸(0.. adjusts, adjusts.. guides, 그 뒤 내장 변수) | 0x7C + u16 변수 칸 | 0x7D + zigzag LEB128 상수
//   연산자    0xC0 val  C1 abs  C2 sqrt | C3 at2  C4 cos  C5 sin  C6 tan  C7 max  C8 min
//             C9 */  CA +-  CB +/  CC ?:  CD mod  CE pin  CF cat2 | D0 sat2
//   adjusts   [이름 바이트… 0x00][zigzag LEB128 기본값] × 개수
//   guide     [대상 변수 칸 1바이트][식 바이트코드][0xFF] — 식 값을 대상 칸에 넣는다(이름이 같으면 덮어쓴다).
//   경로 명령 00 moveTo(x y) 01 lnTo(x y) 02 close 03 cubicBezTo(6) 04 quadBezTo(4) 05 arcTo(wR hR stAng swAng) 뒤에 0xFF
// 피연산자 토큰(0x00..0x80)과 경로 명령 토큰(0x00..0x05)은 자리가 다르다(식 안 / pathLst 바이트코드 안).
// 내장 변수(w, h, l, t, r, b, hc, vc, ss, ls, cd2 …)는 프리셋마다 "정의 없이 쓰인 이름"으로 모아 코드로 적는다.
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { join, dirname, basename } from 'node:path';
import { fileURLToPath } from 'node:url';
const __dirname = dirname(fileURLToPath(import.meta.url));

const args = process.argv.slice(2);
if (!args.length || args.some((a) => a.startsWith('-'))) { console.error('사용: node gen/presets.mjs <presetShapeDefinitions.xml | DrawingMLGeometries.zip> [보충 xml ...]'); process.exit(2); }
const sha256 = (b) => createHash('sha256').update(b).digest('hex');

// ── 작은 XML 읽기(요소·속성만; 글자 내용·주석은 쓰지 않는다) ──────────────────
function parse(s) {
  const root = { tag: '', attrs: {}, kids: [] }; const st = [root];
  const re = /<!--[\s\S]*?-->|<\?[\s\S]*?\?>|<!\[CDATA\[[\s\S]*?\]\]>|<([A-Za-z_][\w.:-]*)((?:\s+[\w.:-]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>|<\/([A-Za-z_][\w.:-]*)\s*>/g;
  let m;
  while ((m = re.exec(s))) {
    if (m[1]) {
      const el = { tag: m[1], attrs: {}, kids: [] };
      const ar = /([\w.:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g; let a;
      while ((a = ar.exec(m[2]))) if (!a[1].startsWith('xmlns')) el.attrs[a[1]] = a[2] ?? a[3];
      st.at(-1).kids.push(el); if (!m[3]) st.push(el);
    } else if (m[4]) { const el = st.pop(); if (el.tag !== m[4]) throw new Error(`닫는 태그가 다름: ${el.tag} ≠ ${m[4]}`); }
  }
  return root;
}
const sources = []; // { 이름, sha256 }
const defs = [];
for (const src of args) {
  let text, srcName, sha;
  if (src.endsWith('.zip')) {
    const out = execFileSync('unzip', ['-p', src, 'presetShapeDefinitions.xml'], { maxBuffer: 1 << 26 });
    text = out.toString('utf8'); srcName = `${src}!presetShapeDefinitions.xml (zip sha256 ${sha256(readFileSync(src))})`; sha = sha256(out);
  } else { const raw = readFileSync(src); text = raw.toString('utf8'); srcName = src; sha = sha256(raw); }
  sources.push({ name: srcName.replace(/^.*\//, ''), sha });
  const doc = parse(text);
  if (doc.kids.length !== 1 || doc.kids[0].tag !== 'presetShapeDefinitons') throw new Error(`${src}: root 요소가 presetShapeDefinitons가 아님`);
  // 보충 자료(둘째 인자부터)는 같은 이름의 앞 정의를 대신한다. 앞 정의는 버린다.
  for (const d of doc.kids[0].kids) {
    if (src !== args[0]) for (let i = defs.length - 1; i >= 0; i--) if (defs[i].tag === d.tag) { console.error(`정정 ${d.tag}: 앞 정의를 보충 자료로 바꿈`); defs.splice(i, 1); }
    defs.push(d);
  }
}

// ── 식 → 바이트코드 ────────────────────────────────────────────────────────
const BIN = { '*/': 1, '+-': 2, '+/': 3, '?:': 4, mod: 5, pin: 6, cat2: 7 };
const UN = { val: 0, abs: 1, sqrt: 2 };
const UN2 = { at2: 3, cos: 4, sin: 5, tan: 6, max: 7, min: 8 };
// 단항·2인자 연산자는 0xC0|n, 3인자 연산자는 0xC8|n, sat2는 0xD0(두 묶음 안에서만 값이 고유하다).
if (new Set(Object.values({ ...UN, ...UN2 })).size !== 9 || new Set(Object.values(BIN)).size !== 7) throw new Error('연산자 코드 겹침');
const ARITY = { val: 1, abs: 1, sqrt: 1, at2: 2, cos: 2, sin: 2, tan: 2, max: 2, min: 2, '*/': 3, '+-': 3, '+/': 3, '?:': 3, mod: 3, pin: 3, cat2: 3, sat2: 3 };
const SAT2 = 0xd0;
const vname = (s) => typeof s === 'string' && /^[A-Za-z_][A-Za-z0-9_]*$|^\d+[A-Za-z][A-Za-z0-9_]*$/.test(s); // 3cd4 같은 이름도 변수다
const vnum = (s) => /^-?\d+$/.test(s);

function compileFormula(toks, vars, name) {
  let op = toks[0];
  if (!(op in ARITY)) throw new Error(`${name}: 모르는 연산자 ${op}`);
  // 원본 XML에 인자가 하나 더 박힌 식이 있다(circularArrow xB·yB: "+- xH 0 dxB 0"). 연산자가 쓰는 앞 인자만 쓴다.
  if (toks.length !== ARITY[op] + 1) {
    if (toks.length <= ARITY[op]) throw new Error(`${name}: 인자가 모자람 ${op} ${toks.length - 1}`);
    console.error(`주의 ${name}: "${toks.join(' ')}" — 앞 ${ARITY[op]}개만 씀`);
    toks = toks.slice(0, ARITY[op] + 1);
  }
  const out = [];
  for (const t of toks.slice(1)) {
    if (vnum(t)) { out.push(0x7d, ...lebI32(Number(t))); continue; }
    if (!(t in vars)) throw new Error(`${name}: 모르는 변수 ${t}`);
    out.push(...operand(vars[t]));
  }
  out.push(op in UN || op in UN2 ? 0xc0 | { ...UN, ...UN2 }[op] : op === 'sat2' ? SAT2 : 0xc8 | BIN[op]);
  return out;
}
const operand = (v) => (v < 0x7c ? [v] : [0x7c, v & 255, v >> 8]);
const num = (s) => { if (!/^-?\d+$/.test(s ?? '')) throw new Error(`정수 아님: ${s}`); return Number(s); };
const CD = 60000; // 1도
// 내장 변수: 칸 종류코드와 값. 0 w 1 h 2 l 3 t 4 r 5 b 6 hc 7 vc 8 ss 9 ls
//   10 상수 각도(n cd d = n·360°/d, 60000분의 1도)  11 w/N  12 h/N  13 ss/N
const BUILTIN = {
  w: { code: 0 }, h: { code: 1 }, l: { code: 2 }, t: { code: 3 }, r: { code: 4 }, b: { code: 5 }, hc: { code: 6 }, vc: { code: 7 }, ss: { code: 8 }, ls: { code: 9 },
};
const builtinOf = (name) => {
  let m;
  if (name in BUILTIN) return BUILTIN[name];
  if ((m = /^(\d*)cd(\d+)$/.exec(name))) return { code: 10, val: Number(m[1] || 1) * 21600000 / Number(m[2]) };
  if ((m = /^(w|h|ss)d(\d+)$/.exec(name))) return { code: { w: 11, h: 12, ss: 13 }[m[1]], val: Number(m[2]) };
  return null;
};

const kids = (el, tag) => el.kids.filter((k) => k.tag === tag);
const EMPTY = { tag: '', attrs: {}, kids: [] };
const one = (el, tag) => kids(el, tag)[0] ?? EMPTY; // 없는 부분(avLst·rect 등)은 빈 것으로 본다

// ── 프리셋별 자료 ──────────────────────────────────────────────────────────
const presets = [];
const undefinedNames = new Map();
for (const d of defs) {
  if (!/^[A-Za-z][A-Za-z0-9]*$/.test(d.tag)) throw new Error(`프리셋 이름 이상: ${d.tag}`);
  const avLst = one(d, 'avLst'), gdLst = one(d, 'gdLst');
  const av = kids(avLst, 'gd').map((g) => ({ name: g.attrs.name, fmla: g.attrs.fmla }));
  const gd = kids(gdLst, 'gd').map((g) => ({ name: g.attrs.name, fmla: g.attrs.fmla }));
  const local = [...new Set([...av, ...gd].map((g) => g.name))];
  // 이름은 처음 나온 차례로 칸을 받는다. gdLst가 있는 이름에 다시 대입하면(circularArrow dxI) 같은 칸에 덮어쓴다.
  // 내장 변수: 이 프리셋에서 정의 없이 쓰인 이름. 뒤쪽 칸에 둔다(종류는 BUILTIN 코드로 적는다).
  const used = new Set();
  for (const g of [...av, ...gd]) for (const t of g.fmla.split(/\s+/).slice(1)) if (vname(t) && !local.includes(t)) used.add(t);
  const scanPts = (el) => {
    for (const k of el.kids) {
      const refs = k.tag === 'pt' || k.tag === 'pos' ? [k.attrs.x, k.attrs.y] : k.tag === 'rect' ? [k.attrs.l, k.attrs.t, k.attrs.r, k.attrs.b] : k.tag === 'cxn' ? [k.attrs.ang] : [];
      for (const a of ['wR', 'hR', 'stAng', 'swAng']) refs.push(k.attrs[a]);
      for (const t of refs) if (t && vname(t) && !local.includes(t)) used.add(t);
      scanPts(k);
    }
  };
  scanPts(d);
  for (const u of used) if (!builtinOf(u)) undefinedNames.set(u, (undefinedNames.get(u) ?? 0) + 1);
  const vars = {};
  local.forEach((n) => { vars[n] ??= Object.keys(vars).length; });
  const built = [...used].sort();
  built.forEach((n, i) => { vars[n] = local.length + i; });
  for (const g of av) { const t = g.fmla.split(/\s+/); if (t[0] !== 'val' || t.length !== 2) throw new Error(`${d.tag}: avLst는 val이어야 함`); }
  const guides = gd.map((g) => [vars[g.name], ...compileFormula(g.fmla.split(/\s+/), vars, `${d.tag}/${g.name}`), 0xff]);
  const cxn = kids(one(d, 'cxnLst'), 'cxn').map((c) => [...compileOperands([c.attrs.ang], vars), ...compileOperands([one(c, 'pos').attrs.x, one(c, 'pos').attrs.y], vars)]);
  const rectEl = one(d, 'rect');
  const rect = rectEl.tag ? compileOperands([rectEl.attrs.l, rectEl.attrs.t, rectEl.attrs.r, rectEl.attrs.b], vars) : [];
  const paths = kids(one(d, 'pathLst'), 'path').map((p) => {
    const code = [];
    for (const k of p.kids) {
      const C = { moveTo: 0, lnTo: 1, close: 2, cubicBezTo: 3, quadBezTo: 4, arcTo: 5 }[k.tag];
      if (C === undefined) throw new Error(`${d.tag}: 모르는 경로 명령 ${k.tag}`);
      code.push(C);
      if (k.tag === 'arcTo') code.push(...compileOperands([k.attrs.wR, k.attrs.hR, k.attrs.stAng, k.attrs.swAng], vars));
      else for (const pt of kids(k, 'pt')) code.push(...compileOperands([pt.attrs.x, pt.attrs.y], vars));
      code.push(0xff);
    }
    const fill = { norm: 0, none: 1, lighten: 2, lightenLess: 3, darken: 4, darkenLess: 5 }[p.attrs.fill ?? 'norm'];
    if (fill === undefined) throw new Error(`${d.tag}: 모르는 fill ${p.attrs.fill}`);
    const stroke = p.attrs.stroke === undefined ? true : { true: true, false: false, 1: true, 0: false }[p.attrs.stroke];
    if (stroke === undefined) throw new Error(`${d.tag}: stroke 값 ${p.attrs.stroke}`);
    return { w: num(p.attrs.w ?? 0), h: num(p.attrs.h ?? 0), fill, stroke, code };
  });
  presets.push({ name: d.tag, av: av.map((g) => num(g.fmla.split(/\s+/)[1])), avNames: av.map((g) => g.name), guides, cxn, rect, paths, nvars: Object.keys(vars).length, built });
}
function compileOperands(toks, vars) {
  const out = [];
  for (const t of toks) {
    if (vnum(t)) out.push(0x7d, ...lebI32(Number(t)));
    else { if (!(t in vars)) throw new Error(`모르는 변수 ${t}`); out.push(...operand(vars[t])); }
  }
  return out;
}

// ── Rust 출력 ─────────────────────────────────────────────────────────────
const names = presets.map((p) => p.name);
// 원본 XML은 upDownArrow를 두 번 똑같이 싣고 있다. 첫 것만 쓴다(내용이 다르면 중단).
{
  const seen = new Map();
  for (const p of presets) {
    const sig = JSON.stringify([p.av, p.guides, p.cxn, p.rect, p.paths]);
    if (!seen.has(p.name)) seen.set(p.name, sig);
    else if (seen.get(p.name) !== sig) throw new Error(`프리셋 ${p.name} 정의가 둘인데 내용이 다름`);
  }
  for (let i = presets.length - 1; i >= 0; i--) if (presets.indexOf(presets.find((q) => q.name === presets[i].name)) !== i) presets.splice(i, 1);
}
const sorted = [...presets].sort((a, b) => (a.name < b.name ? -1 : 1));
const bytes = []; const strb = []; const idx = [];
const push = (...b) => bytes.push(...b);
const sz = (n) => { // 길이 가변 수: 0..253 한 바이트, 254 = 뒤에 u16, 255 = 뒤에 u32
  if (n <= 253) push(n); else if (n <= 65535) push(254, n & 255, n >> 8); else push(255, n & 255, (n >> 8) & 255, (n >> 16) & 255, n >>> 24);
};
for (const p of sorted) {
  const s = bytes.length;
  push(p.nvars, p.av.length);
  for (let i = 0; i < p.av.length; i++) { push(...Buffer.from(p.avNames[i])); push(0, ...lebI32(p.av[i])); } // 이름\0 + 기본값
  push(p.built.length);
  for (const b of p.built) { const k = builtinOf(b); push(k.code, ...lebI32(k.val ?? 0)); }
  sz(p.guides.length); for (const g of p.guides) { sz(g.length); push(...g); }
  sz(p.cxn.length); for (const c of p.cxn) { sz(c.length); push(...c); }
  sz(p.rect.length); push(...p.rect);
  push(p.paths.length);
  for (const path of p.paths) {
    push(path.fill | (path.stroke ? 0x80 : 0), ...lebI64(path.w), ...lebI64(path.h));
    sz(path.code.length); push(...path.code);
  }
  const off = strb.length; strb.push(...Buffer.from(p.name));
  idx.push([p.name, off, strb.length, s, bytes.length]);
}
function lebI32(n) { let z = (n << 1) ^ (n >> 31); const b = []; do { const x = z & 0x7f; z >>>= 7; b.push(z ? x | 0x80 : x); } while (z); return b; }
function lebI64(n) { const m = BigInt(n); let z = (m << 1n) ^ (m >> 63n); const b = []; do { const x = Number(z & 0x7fn); z >>= 7n; b.push(z ? x | 0x80 : x); } while (z); return b; }
const chunk = (arr, per) => { const out = []; for (let i = 0; i < arr.length; i += per) out.push(arr.slice(i, i + per)); return out; };
const TBL = (arr, per) => { const out = []; for (let i = 0; i < arr.length; i += per) out.push(arr.slice(i, i + per).join(',')); return out; };
const esc = (s) => s.replace(/\\/g, '\\\\').replace(/"/g, '\\"');
const rust = `// 생성 파일 — 손으로 고치지 않는다. crates/dw-pptx/gen/presets.mjs가 만든다.
// 출처: ${sources.map((s) => `${s.name} sha256 ${s.sha}`).join(' / ')}
// 라이선스·고지: 저장소 NOTICE(도형 표 항목). 표 형식은 gen/presets.mjs 머리 주석 참고.

/// 프리셋 개수(ECMA-376 ST_ShapeType).
pub const PRESET_COUNT: usize = ${sorted.length};
/// 이름표(바이트 단위로 이어 붙임). 이름순이라 이분 탐색한다.
pub const PRESET_NAMES: &str = concat!(${chunk(sorted.map((p) => p.name), 12).map((g) => `"${g.join('')}"`).join(',\n    ')});
/// 이름 구간(시작, 끝)과 표 위치(시작, 끝) — 이름순.
pub const PRESET_INDEX: &[(u32, u32, u32, u32)] = &[
${idx.map(([n, a, b, s, e]) => `    (${a}, ${b}, ${s}, ${e}), // ${n}`).join('\n')}
];
/// 도형 표 바이트코드.
pub const PRESET_DATA: &[u8] = &[
${TBL(bytes, 36).map((l) => `    ${l},`).join('\n')}
];
`;
const out = join(__dirname, '..', 'src', 'geom', 'presets_gen.rs');
writeFileSync(out, rust);
// 정렬 확인(이분 탐색 전제)
for (let i = 1; i < sorted.length; i++) if (!(sorted[i - 1].name < sorted[i].name)) throw new Error('정렬 안 됨');
console.log(`presets ${sorted.length}, data ${bytes.length} B, names ${strb.length} B → ${out}`);
console.log('max vars', Math.max(...presets.map((p) => p.nvars)), 'guides', presets.reduce((a, p) => a + p.guides.length, 0), 'paths', presets.reduce((a, p) => a + p.paths.length, 0));
