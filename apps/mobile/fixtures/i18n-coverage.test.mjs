// 사전 검사: 코드의 모든 번역 키(t·tk·tc·index.html)가 영문 사전과 각 언어 사전에 있는지, 쓰지 않는 키가 없는지,
// 자리표시자가 원문과 같은지, 번역에 한글이 남지 않았는지. 새 문구를 넣으면 i18n-en-*.ts와 i18n-<언어>.ts 모두에 넣는다.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const unq = (s) => JSON.parse(`"${s}"`);
const files = readdirSync(SRC).filter((f) => /\.ts$/.test(f));
const dict = new Map();
for (const f of files.filter((f) => /^i18n-en-\w+\.ts$/.test(f))) {
  for (const m of readFileSync(join(SRC, f), "utf8").matchAll(/^\s*"((?:[^"\\]|\\.)*)"\s*:\s*"((?:[^"\\]|\\.)*)"\s*,?\s*$/gm)) dict.set(unq(m[1]), unq(m[2]));
}
const used = new Map();
for (const f of files.filter((f) => !f.startsWith("i18n"))) {
  for (const m of readFileSync(join(SRC, f), "utf8").matchAll(/\bt[k]?\(\s*"((?:[^"\\]|\\.)*)"/g)) used.set(unq(m[1]), f);
  for (const m of readFileSync(join(SRC, f), "utf8").matchAll(/\btc\(\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"/g)) used.set(`${unq(m[1])}|${unq(m[2])}`, f);
}
const html = readFileSync(join(SRC, "..", "index.html"), "utf8");
for (const m of html.matchAll(/data-i18n="([^"]+)"/g)) used.set(m[1], "index.html");
for (const m of html.matchAll(/data-i18n-attr="([^"]+)"/g)) for (const p of m[1].split("|")) used.set(p.slice(p.indexOf(":") + 1), "index.html");

test("every t() key has an English entry", () => {
  const missing = [...used].filter(([k]) => !dict.has(k)).map(([k, f]) => `${f}: ${k}`);
  assert.deepEqual(missing, []);
});
test("no unused English entries (remove keys the code no longer uses)", () => {
  const unused = [...dict.keys()].filter((k) => !used.has(k));
  assert.deepEqual(unused, []);
});
test("placeholders match", () => {
  const ph = (s) => [...s.matchAll(/\{(\w+)(?:\|[^|}]*\|[^}]*)?\}/g)].map((m) => m[1]).sort().join(",");
  const bad = [...dict].filter(([k, v]) => ph(k) !== ph(v)).map(([k]) => k);
  assert.deepEqual(bad, []);
});
test("English entries contain no Hangul", () => {
  const bad = [...dict].filter(([, v]) => /[가-힣]/.test(v)).map(([k]) => k);
  assert.deepEqual(bad, []);
});

// ── 다른 언어 사전(i18n-<코드>.ts): 영문 사전의 모든 키가 있고, 자리표시자가 원문과 같고, 한글이 남지 않는다 ──
const ph = (s) => [...s.matchAll(/\{(\w+)(?:\|[^|}]*\|[^}]*)?\}/g)].map((m) => m[1]).sort().join(",");
for (const f of files.filter((f) => /^i18n-(?!en)[a-zA-Z-]+\.ts$/.test(f) && f !== "i18n.ts")) {
  const d = new Map();
  for (const m of readFileSync(join(SRC, f), "utf8").matchAll(/^\s*"((?:[^"\\]|\\.)*)"\s*:\s*"((?:[^"\\]|\\.)*)"\s*,?\s*$/gm)) d.set(unq(m[1]), unq(m[2]));
  test(`${f}: complete, placeholders, no Hangul`, () => {
    assert.deepEqual([...dict.keys()].filter((k) => !d.has(k)), [], "missing keys");
    assert.deepEqual([...d].filter(([k, v]) => ph(k) !== ph(v)).map(([k]) => k), [], "placeholder mismatch");
    assert.deepEqual([...d].filter(([, v]) => /[가-힣]/.test(v)).map(([k]) => k), [], "Hangul in value");
  });
}
