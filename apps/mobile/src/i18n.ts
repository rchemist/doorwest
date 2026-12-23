// 다국어: 한국어 원문이 곧 키다. ko는 키를 그대로 돌려주므로 한국어 동작은 바뀌지 않는다.
// 언어를 늘릴 때: src/i18n-<코드>.ts 사전(`export default { "원문": "번역", … }`)을 만들고
// 아래 LANGUAGES와 LOADERS에 한 줄씩 넣는다. 고른 언어의 사전만 부팅 때 읽는다(boot.ts → loadLocaleDict()).
// 찾는 순서: 고른 언어 사전 → 영어 사전 → 한국어 원문(빠진 번역이 화면을 깨지 않는다).
import { EN } from "./i18n-en.ts";

/** 앱이 지원하는 언어. name은 그 언어 자신의 이름(설정 목록에 그대로 보인다). */
export const LANGUAGES = [
  { code: "ko", name: "한국어" },
  { code: "en", name: "English" },
  { code: "ja", name: "日本語" },
  { code: "zh-Hans", name: "简体中文" },
  { code: "zh-Hant", name: "繁體中文" },
  { code: "es", name: "Español" },
  { code: "fr", name: "Français" },
  { code: "de", name: "Deutsch" },
  { code: "pt", name: "Português" },
  { code: "vi", name: "Tiếng Việt" },
] as const;

export type Locale = (typeof LANGUAGES)[number]["code"];
/** 설정 값: "auto"는 기기 언어를 따른다. */
export type LocaleChoice = Locale | "auto";

type Dict = Record<string, string>;
const LOADERS: Partial<Record<Locale, () => Promise<{ default: Dict }>>> = {
  ja: () => import("./i18n-ja.ts"),
  "zh-Hans": () => import("./i18n-zh-Hans.ts"),
  "zh-Hant": () => import("./i18n-zh-Hant.ts"),
  es: () => import("./i18n-es.ts"),
  fr: () => import("./i18n-fr.ts"),
  de: () => import("./i18n-de.ts"),
  pt: () => import("./i18n-pt.ts"),
  vi: () => import("./i18n-vi.ts"),
};

const STORE_KEY = "dw-locale";
const isLocale = (v: unknown): v is Locale => LANGUAGES.some((l) => l.code === v);

/** 저장된 설정. 없거나 모르는 값이면 "auto". */
export function getLocaleChoice(): LocaleChoice {
  try {
    const v = typeof localStorage !== "undefined" ? localStorage.getItem(STORE_KEY) : null;
    return isLocale(v) ? v : "auto";
  } catch { return "auto"; }
}

/** BCP 47 언어 태그 하나를 지원 언어로. 못 고르면 null. */
export function matchLocale(tag: string): Locale | null {
  const parts = tag.toLowerCase().split(/[-_]/);
  const base = parts[0];
  if (base === "zh") {
    // 번체: Hant 표기 또는 대만·홍콩·마카오. 그 밖(Hans·중국·싱가포르·표기 없음)은 간체.
    return parts.includes("hant") || parts.some((p) => p === "tw" || p === "hk" || p === "mo") ? "zh-Hant" : "zh-Hans";
  }
  return isLocale(base) ? base : null;
}

/** 기기 언어 목록에서 지원하는 첫 언어. 하나도 없으면 en(전 세계 기본), 기기 언어를 모르면 ko. */
export function deviceLocale(): Locale {
  if (typeof navigator === "undefined") return "ko";
  const langs = (navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language]).filter(Boolean);
  if (!langs.length) return "ko";
  for (const l of langs) {
    const m = matchLocale(l);
    if (m) return m;
  }
  return "en";
}

export function detectLocale(): Locale {
  if (typeof document === "undefined") return "ko"; // node 테스트: Node의 navigator.language에 끌려가지 않는다
  const c = getLocaleChoice();
  return c === "auto" ? deviceLocale() : c;
}

let current: Locale = detectLocale();
let dict: Dict | null = current === "en" ? EN : null;

export function getLocale(): Locale { return current; }

/** 날짜·숫자 형식(Intl)에 넘길 언어 태그. */
export function intlLocale(): string {
  return current === "zh-Hans" ? "zh-CN" : current === "zh-Hant" ? "zh-TW" : current;
}

/**
 * 고른 언어의 사전을 읽는다. 앱 모듈보다 먼저 끝나야 모듈 최상위의 t()도 맞는 언어가 된다(boot.ts).
 * 읽지 못하면 영어로 떨어진다.
 */
export async function loadLocaleDict(): Promise<void> {
  const load = LOADERS[current];
  if (!load) return;
  try { dict = (await load()).default; } catch { dict = EN; }
}

/**
 * 설정에서 언어를 바꾼다. 문구는 모듈을 읽을 때 정해지는 곳이 있으므로
 * 호출한 쪽이 바로 다시 불러온다(location.reload()). 반환값: 실제 적용될 언어.
 */
export function setLocaleChoice(c: LocaleChoice): Locale {
  try {
    if (c === "auto") localStorage.removeItem(STORE_KEY);
    else localStorage.setItem(STORE_KEY, c);
  } catch { /* 기억만 못 한다 */ }
  return c === "auto" ? deviceLocale() : c;
}

const plural = new Map<string, Intl.PluralRules>();
function isOne(lang: string, n: number): boolean {
  let r = plural.get(lang);
  if (!r) { try { r = new Intl.PluralRules(lang); } catch { r = new Intl.PluralRules("en"); } plural.set(lang, r); }
  return r.select(n) === "one";
}

/**
 * 자리표시자를 채운다. `{name}`은 값 그대로, 번역문의 `{n|page|pages}`는 "1 page"·"3 pages"처럼
 * 그 언어의 복수 규칙(Intl.PluralRules)으로 꼴을 고른다. 한국어 원문에는 복수형 문법을 쓰지 않는다.
 */
function fill(raw: string, lang: string, params?: Record<string, string | number>): string {
  if (!params) return raw;
  return raw
    .replace(/\{(\w+)\|([^|}]*)\|([^}]*)\}/g, (m, k, one, other) => (k in params ? `${params[k]} ${isOne(lang, Number(params[k])) ? one : other}` : m))
    .replace(/\{(\w+)\}/g, (m, k) => (k in params ? String(params[k]) : m));
}

/** 키 하나를 고른 언어 → 영어 순으로 찾는다. 찾은 문장과 그 언어를 돌려준다. */
function lookup(key: string): [string, string] | null {
  const own = dict?.[key];
  if (own !== undefined) return [own, intlLocale()];
  const en = EN[key];
  return en === undefined ? null : [en, "en"];
}

/**
 * 번역 키 선언: 원문을 그대로 돌려준다. 배열·표에 모아 두었다가 나중에 t(변수)로 번역하는 문구는
 * 여기로 감싼다. 검사(fixtures/i18n-*.test.mjs)가 이 표시로 키를 찾는다.
 */
export function tk<T extends string>(ko: T): T { return ko; }

/** 번역해 자리표시자를 채운다. ko면 원문을 그대로 쓴다. */
export function t(ko: string, params?: Record<string, string | number>): string {
  if (current === "ko") return fill(ko, "ko", params);
  const hit = lookup(ko);
  return hit ? fill(hit[0], hit[1], params) : fill(ko, "ko", params);
}

/**
 * 같은 한국어가 화면마다 다른 뜻일 때(예: 서명 "지우기"=Clear, 문서 "지우기"=Delete).
 * 사전 키는 "문맥|원문". 문맥 키가 없으면 t(ko)와 같다. ko 출력은 원문 그대로.
 */
export function tc(ctx: string, ko: string, params?: Record<string, string | number>): string {
  if (current === "ko") return t(ko, params);
  const hit = lookup(`${ctx}|${ko}`);
  return hit ? fill(hit[0], hit[1], params) : t(ko, params);
}

/** index.html 정적 문구: data-i18n(텍스트)·data-i18n-attr="aria-label:키|title:키"를 부팅 때 한 번 바꾼다. */
export function applyStatic(root: ParentNode = document): void {
  document.documentElement.lang = current;
  if (current === "ko") return;
  root.querySelectorAll<HTMLElement>("[data-i18n]").forEach((el) => {
    const key = el.getAttribute("data-i18n") || el.textContent?.trim() || "";
    if (key) el.textContent = t(key);
  });
  root.querySelectorAll<HTMLElement>("[data-i18n-attr]").forEach((el) => {
    for (const pair of (el.getAttribute("data-i18n-attr") || "").split("|")) {
      const i = pair.indexOf(":");
      if (i > 0) el.setAttribute(pair.slice(0, i), t(pair.slice(i + 1)));
    }
  });
}
