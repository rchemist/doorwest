// 다국어 검사용 스캐너: 소스의 문자열 리터럴과 번역 키 자리 판단. fixtures/i18n-*.test.mjs가 쓴다.
export const HANGUL = /[가-힣ㄱ-ㅎㅏ-ㅣ]/;

/**
 * 소스에서 문자열 리터럴을 꺼낸다: { text, start, quote }. 템플릿의 ${…}는 "${}"로 접고 그 안의 코드도 같은 규칙으로 읽는다.
 * 주석·정규식 리터럴은 건너뛴다(정규식은 직전 글자로 판단하는 흔한 근사).
 */
export function literals(code) {
  const out = [];
  const n = code.length;
  let i = 0;

  function scanCode(untilBrace) {
    let prev = "";
    let prevWord = "";
    let depth = 0;
    const regexAllowed = () =>
      prev === "" || "(,=:[!&|?{};+-*%<>~^".includes(prev) || /^(return|typeof|case|in|of|delete|void|throw|new|else|do|yield|await)$/.test(prevWord);
    while (i < n) {
      const c = code[i];
      if (c === "/" && code[i + 1] === "/") { while (i < n && code[i] !== "\n") i++; continue; }
      if (c === "/" && code[i + 1] === "*") { const e = code.indexOf("*/", i + 2); i = e < 0 ? n : e + 2; continue; }
      if (c === "'" || c === '"' || c === "`") { readString(c); prev = "a"; prevWord = ""; continue; }
      if (c === "/" && regexAllowed()) {
        i++;
        let cls = false;
        while (i < n) {
          const d = code[i];
          if (d === "\\") { i += 2; continue; }
          if (d === "[") cls = true;
          else if (d === "]") cls = false;
          else if ((d === "/" && !cls) || d === "\n") break;
          i++;
        }
        i++;
        while (i < n && /[a-z]/i.test(code[i])) i++;
        prev = "a"; prevWord = "";
        continue;
      }
      if (/\s/.test(c)) { i++; continue; }
      if (/[\w$]/.test(c)) {
        let w = "";
        while (i < n && /[\w$]/.test(code[i])) w += code[i++];
        prev = "a"; prevWord = w;
        continue;
      }
      if (c === "{") depth++;
      if (c === "}") {
        if (untilBrace && depth === 0) { i++; return; }
        depth--;
      }
      prev = c === ")" || c === "]" ? "a" : c;
      prevWord = "";
      i++;
    }
  }

  function readString(q) {
    const start = i;
    i++;
    let text = "";
    while (i < n && code[i] !== q) {
      if (code[i] === "\\") { text += code.slice(i, i + 2); i += 2; continue; }
      if (q === "`" && code[i] === "$" && code[i + 1] === "{") {
        text += "${}";
        i += 2;
        scanCode(true);
        continue;
      }
      if (q !== "`" && code[i] === "\n") break; // 닫히지 않은 따옴표: 줄 끝에서 끊는다
      text += code[i++];
    }
    i++;
    out.push({ text, start, quote: q });
  }

  scanCode(false);
  return out;
}

/** 리터럴이 번역 키 자리인가: t("…"·tk("…"·tc("문맥", "…" 또는 tc("문맥"… 의 첫 인자. */
export function isKey(code, lit) {
  if (lit.quote === "`") return false; // 키는 템플릿이 될 수 없다
  const before = code.slice(Math.max(0, lit.start - 200), lit.start);
  return /\b(t|tk|tc)\(\s*$/.test(before) || /\btc\(\s*"(?:[^"\\]|\\.)*"\s*,\s*$/.test(before);
}
