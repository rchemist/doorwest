// 언어 사전에 빠진 번역 키를 뽑는다: node scripts/i18n-missing.mjs [출력.json]
// 출력: { "<언어 코드>": { "한국어 원문": "English(참고)" , … }, … } — 번역가(사람·워커)에게 그대로 넘긴다.
// 영문 사전(i18n-en-*.ts)이 기준이다. 새 문구는 먼저 t("…")와 영문 사전에 넣고 이 스크립트로 나머지 언어 몫을 뽑는다.
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const unq = (s) => JSON.parse(`"${s}"`);
const read = (f) => {
  const d = {};
  for (const m of readFileSync(join(SRC, f), "utf8").matchAll(/^\s*"((?:[^"\\]|\\.)*)"\s*:\s*"((?:[^"\\]|\\.)*)"\s*,?\s*$/gm)) d[unq(m[1])] = unq(m[2]);
  return d;
};
const files = readdirSync(SRC);
const en = Object.assign({}, ...files.filter((f) => /^i18n-en-\w+\.ts$/.test(f)).map(read));
const out = {};
for (const f of files.filter((f) => /^i18n-(?!en)[a-zA-Z-]+\.ts$/.test(f))) {
  const have = read(f);
  const miss = Object.fromEntries(Object.entries(en).filter(([k]) => !(k in have)));
  if (Object.keys(miss).length) out[f.slice(5, -3)] = miss;
}
const text = JSON.stringify(out, null, 1);
if (process.argv[2]) writeFileSync(process.argv[2], text + "\n");
else console.log(text);
console.error(Object.entries(out).map(([c, m]) => `${c}: ${Object.keys(m).length}`).join(", ") || "all languages complete");
