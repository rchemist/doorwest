// 화면 문구: 한국어 원문을 t("…")로 감싸고, 영문 사전은 i18n-en.ts에
// 같은 키로 둔다. 언어는 시스템을 따른다(ko → 한국어, 그 밖 → 영어). 지금은 ko·en만.
import { en } from './i18n-en';

export type Lang = 'ko' | 'en';

function systemLang(): Lang {
  const nav = typeof navigator === 'undefined' ? '' : (navigator.language ?? '');
  return nav.toLowerCase().startsWith('ko') ? 'ko' : 'en';
}

let lang: Lang = systemLang();

/** 현재 언어. 메뉴 언어(Rust)와 맞추려는 확인 용도. */
export const currentLang = (): Lang => lang;

/** 한국어 원문을 현재 언어 문구로 바꾼다. 사전에 없는 키는 원문을 그대로 돌려준다. */
export const t = (ko: string): string => (lang === 'ko' ? ko : (en[ko] ?? ko));

/** 자리표시자 하나를 치환한다. 사전 값에 `{n}` 같은 자리가 있을 때 쓴다. */
export const tx = (ko: string, vars: Record<string, string | number>): string => {
  let s = t(ko);
  for (const [k, v] of Object.entries(vars)) s = s.replaceAll(`{${k}}`, String(v));
  return s;
};
