// 다국어 누락 막기: 화면 문구를 t()/tc()/tk() 없이 한국어로 그냥 쓰면 실패한다.
// - src/*.ts의 문자열·템플릿 리터럴 중 한글이 든 것을 모두 찾고, t("…")·tc("문맥", "…")·tk("…")의 키가 아니면 위반.
// - 일부러 한국어로 두는 것(한국어 문서를 찾는 정규식 밖 키워드, 엔진에 넘기는 내부 값, 오류 내부 문구 등)은
//   fixtures/i18n-allow.json에 파일별로 적는다. 목록에만 있고 코드에서 사라진 항목도 실패(목록을 정리하라).
// - index.html: 한글 글자는 data-i18n, 한글 aria-label·title·placeholder는 data-i18n-attr가 있어야 한다.
// 주석·정규식 리터럴 안의 한글은 보지 않는다.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { HANGUL, isKey, literals } from "./i18n-scan.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = join(HERE, "..", "src");

const allow = JSON.parse(readFileSync(join(HERE, "i18n-allow.json"), "utf8"));
const files = readdirSync(SRC).filter((f) => f.endsWith(".ts") && !f.startsWith("i18n") && !f.endsWith(".d.ts"));

test("no hard-coded Korean outside t()/tc()/tk() (src/*.ts)", () => {
  const bad = [];
  const stale = [];
  for (const f of files) {
    const code = readFileSync(join(SRC, f), "utf8");
    const found = new Set();
    for (const lit of literals(code)) {
      if (!HANGUL.test(lit.text) || isKey(code, lit)) continue;
      found.add(lit.text);
      if (!(allow[f] ?? []).includes(lit.text)) {
        const line = code.slice(0, lit.start).split("\n").length;
        bad.push(`${f}:${line} ${lit.quote}${lit.text.slice(0, 60)}${lit.quote}`);
      }
    }
    for (const a of allow[f] ?? []) if (!found.has(a)) stale.push(`${f}: ${a}`);
  }
  for (const f of Object.keys(allow)) if (!files.includes(f)) stale.push(`${f} (file gone)`);
  assert.deepEqual(bad, [], "화면 문구는 t(\"…\")로 감싸고 사전(i18n-en-*.ts·i18n-<언어>.ts)에 넣는다. 일부러 남기는 내부 값이면 fixtures/i18n-allow.json에 적는다");
  assert.deepEqual(stale, [], "fixtures/i18n-allow.json에서 코드에 없는 항목을 지운다");
});

test("index.html Korean text and attributes are marked for translation", () => {
  const html = readFileSync(join(SRC, "..", "index.html"), "utf8").replace(/<!--[\s\S]*?-->/g, "");
  const bad = [];
  // 글자: 바로 앞 여는 태그에 data-i18n이 있어야 한다
  for (const m of html.matchAll(/<([a-z0-9]+)([^>]*)>([^<]*)/gi)) {
    const text = m[3].trim();
    if (!text || !HANGUL.test(text)) continue;
    if (/^(script|style)$/i.test(m[1])) continue;
    if (!/\sdata-i18n(=|\s|$)/.test(m[2])) bad.push(`text: ${text.slice(0, 40)}`);
  }
  // 속성: 한글 aria-label·title·placeholder·alt는 data-i18n-attr에 같은 이름이 있어야 한다
  for (const m of html.matchAll(/<[a-z0-9]+([^>]*)>/gi)) {
    const attrs = m[1];
    const marked = /data-i18n-attr="([^"]*)"/.exec(attrs)?.[1] ?? "";
    for (const a of attrs.matchAll(/\s(aria-label|title|placeholder|alt)="([^"]*)"/g)) {
      if (HANGUL.test(a[2]) && !marked.split("|").some((p) => p.startsWith(`${a[1]}:`))) bad.push(`attr ${a[1]}: ${a[2]}`);
    }
  }
  assert.deepEqual(bad, []);
});
