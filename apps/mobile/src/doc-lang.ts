// 문서 언어 판별: 읽어 주기가 문서의 언어 음성으로 읽도록, 화면 글 앞 4000자만 보고 언어를 가린다.
// 규칙은 문자 체계가 우선이다. 한글 음절이 글자의 20% 이상이면 ko, 가나가 2% 이상이면 ja,
// 한자가 30% 이상(한글·가나는 이 지점까지 오지 못하므로 거의 없다)이면 zh이고 간체·번체는
// 간체 전용·번체 전용 글자 출현 수로 가린다. 라틴은 베트남어 성조 글자가 1% 이상이면 vi,
// 그 밖은 언어마다 모아 둔 자주 쓰는 말 점수(es·pt는 서로 겹치지 않는 고유 말에 무게 2)로 가린다.
// 어디에도 못 미치면(숫자·기호뿐, 단어가 너무 적거나 점수가 낮은 글) 영어로 둔다.
// DOM·invoke를 쓰지 않는 순수 모듈이므로 node 시험(fixtures/doc-lang.test.mjs)에서 그대로 돈다.

export type DocLang = 'ko' | 'ja' | 'zh-Hans' | 'zh-Hant' | 'en' | 'es' | 'fr' | 'de' | 'pt' | 'vi';

/** 앞 4000자만 본다(문서 뒤쪽까지 읽지 않고 빠르게 가리기 위함). */
const HEAD = 4000;
const KO_RATIO = 0.2; // 한글 음절이 글자의 20% 이상
const JA_RATIO = 0.02; // 가나가 2% 이상
const ZH_RATIO = 0.3; // 한자가 30% 이상. 글자 수가 적은 문서의 우연을 막는 최소 한자 수도 둔다
const ZH_FLOOR = 10;
const VI_RATIO = 0.01; // 베트남어 성조 글자가 라틴 글자의 1% 이상
const MIN_WORDS = 20; // 자주 쓰는 말 점수를 믿을 만한 최소 단어 수
const MIN_TOP = 3; // 최고 점수가 이것 못 미치면 언어를 못 정한다

const isHangul = (c: number) => c >= 0xac00 && c <= 0xd7a3;
const isKana = (c: number) => (c >= 0x3040 && c <= 0x309f) || (c >= 0x30a0 && c <= 0x30ff) || (c >= 0x31f0 && c <= 0x31ff);
const isHan = (c: number) => (c >= 0x3400 && c <= 0x9fff) || (c >= 0xf900 && c <= 0xfaff);
// 라틴 문자(악센트·베트남어 글자 포함). ×(D7)·÷(F7)는 기호라 뺀다.
const isLatin = (c: number) => (c >= 0x41 && c <= 0x5a) || (c >= 0x61 && c <= 0x7a) || (c >= 0xc0 && c <= 0x24f && c !== 0xd7 && c !== 0xf7);

// 베트남어 성조·기식 글자(1% 이상이면 vi). 대문자는 소문자 집합에서 만든다.
const VI_CHARS = 'ạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹđ';
const VI = new Set([...VI_CHARS, ...VI_CHARS.toUpperCase()]);

// 간체에만 쓰는 글자와 번체에만 쓰는 글자(짝지은 모양). 출현 수가 같으면 간체로 본다.
const HANS_ONLY = '这个们说时为国会来对学经发过与东书长门问题见现么';
const HANT_ONLY = '這個們說時為國會來對學經發過與東書長門問題見現麼';
const HANS_SET = new Set([...HANS_ONLY]);
const HANT_SET = new Set([...HANT_ONLY]);

// 자주 쓰는 말 점수. 값이 2면(es·pt가 함께 쓰는 말과 구별되는 고유 말) 점수를 두 배로 준다.
// es·pt는 겹치는 말이 많아 서로의 고유 말(el·los·y·está·también / não·você·também·são·uma·os)에 무게를 둔다.
type Common = Record<string, number>;
const COMMON: Array<[DocLang, Common]> = [
  ['en', {
    the: 1, and: 1, of: 1, to: 1, is: 1, for: 1, with: 1, please: 1, your: 1, this: 1,
    that: 1, from: 1, will: 1, have: 1, not: 1, you: 1, we: 1, are: 1, at: 1, on: 1,
    by: 1, as: 1, it: 1, be: 1,
  }],
  ['es', {
    el: 2, los: 2, las: 2, y: 2, 'está': 2, 'también': 2, del: 2, es: 2, son: 2, 'más': 2,
    la: 1, de: 1, que: 1, por: 1, para: 1, con: 1, una: 1, en: 1, como: 1, su: 1, pero: 1, o: 1,
  }],
  ['fr', {
    le: 2, les: 2, des: 2, et: 2, est: 2, du: 2, avec: 2, vous: 2, dans: 2, pas: 2,
    au: 2, il: 2, je: 2, nous: 2, la: 1, une: 1, un: 1, pour: 1, en: 1, que: 1, sur: 1, ce: 1, si: 1,
  }],
  ['de', {
    der: 2, die: 2, das: 2, und: 2, ist: 2, nicht: 2, mit: 2, 'für': 2, sie: 2, ein: 2,
    auch: 1, den: 1, dem: 1, des: 1, sich: 1, wir: 1, aber: 1, oder: 1, auf: 1, bei: 1, im: 1, zum: 1,
  }],
  ['pt', {
    'não': 2, 'você': 2, 'também': 2, 'são': 2, uma: 2, os: 2, dos: 2, das: 2, e: 2, isso: 2, pelo: 2,
    o: 1, a: 1, de: 1, que: 1, para: 1, com: 1, em: 1, um: 1, seu: 1, mais: 1,
  }],
];

/** 간체·번체 가리기: 전용 글자 출현 수가 같으면 간체. */
function zhVariant(s: string): DocLang {
  let hans = 0;
  let hant = 0;
  for (const ch of s) {
    if (HANS_SET.has(ch)) hans++;
    else if (HANT_SET.has(ch)) hant++;
  }
  return hans >= hant ? 'zh-Hans' : 'zh-Hant';
}

/** 라틴 글: 자주 쓰는 말 점수로 가른다. 단어가 20개 미만이거나 최고 점수가 3 미만이면 en. */
function latinLang(s: string): DocLang {
  const words = s.toLowerCase().match(/\p{L}+/gu) ?? [];
  if (words.length < MIN_WORDS) return 'en';
  const score: Record<'en' | 'es' | 'fr' | 'de' | 'pt', number> = { en: 0, es: 0, fr: 0, de: 0, pt: 0 };
  for (const w of words) {
    for (const [lang, list] of COMMON) {
      const v = list[w];
      if (v) score[lang as keyof typeof score] += v;
    }
  }
  let best: DocLang = 'en';
  let bestScore = 0;
  for (const lang of ['es', 'pt', 'fr', 'de', 'en'] as const) {
    if (score[lang] > bestScore) { best = lang; bestScore = score[lang]; }
  }
  return bestScore < MIN_TOP ? 'en' : best;
}

/** 문서 언어를 가린다. 앞 4000자만 보고, 아무 근거도 없으면 en을 돌려준다. */
export function detectDocLang(text: string): DocLang {
  const s = text.slice(0, HEAD);
  let hangul = 0;
  let kana = 0;
  let han = 0;
  let latin = 0;
  let vi = 0;
  for (const ch of s) {
    const c = ch.codePointAt(0)!;
    if (isHangul(c)) hangul++;
    else if (isKana(c)) kana++;
    else if (isHan(c)) han++;
    else if (isLatin(c)) { latin++; if (VI.has(ch)) vi++; }
  }
  const letters = hangul + kana + han + latin;
  if (!letters) return 'en';
  if (hangul / letters >= KO_RATIO) return 'ko';
  if (kana / letters >= JA_RATIO) return 'ja';
  if (han / letters >= ZH_RATIO && han >= ZH_FLOOR) return zhVariant(s);
  if (latin && vi / latin >= VI_RATIO) return 'vi';
  return latinLang(s);
}
