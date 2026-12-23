// 보낼 때 파일 이름 제안.
// 받은 문서 이름에서 [붙임1]·(양식)·복사본·(1)·날짜 꼬리 같은 군더더기를 걷고,
// 문서를 고쳤으면 채운 사람 이름을 붙여 공유 시트의 "파일 이름" 줄에 제안한다.
// 순수 이름 모듈이다 — 공유 시트 연결은 앱 셸 몫이다.

/** 이름을 몸통과 확장자로 나눈다. 확장자는 마지막 점 뒤의 영숫자 덩어리(예: hwp, pdf). */
function splitExt(name: string): { base: string; ext: string } {
  const m = /\.([A-Za-z0-9]+)$/.exec(name);
  if (!m) return { base: name, ext: '' };
  return { base: name.slice(0, name.length - m[0].length), ext: m[1] };
}

// 군더더기 걷기 규칙. 아래 패스들을 결과가 더 바뀌지 않을 때까지 되풀이한다.
const MDOT = '(?:0[1-9]|1[0-2])'; // 달 01~12
const DDOT = '(?:0[1-9]|[12]\\d|3[01])'; // 날 01~31 (달·날이 실제 날짜일 때만 꼬리로 인정)
const MD = `${MDOT}${DDOT}`;

const LEADING_TAG = /^(?:\[[^\]】]*\]|【[^】]*】)[ \t]*/; // 앞 [붙임1]/[별지 제3호]/【서식】 (붙어 있으면 죄다)
const PAREN_TAG = /[(（]\s*(?:붙임|별지|서식)[^)）]*[)）]/g; // (붙임..)/(별지..)/(서식..) — 어디든
const PAREN_FORM = /[(（]\s*양식\s*[)）]/g; // (양식)
const TAIL_FORM = /(?:\s+|[_-])(?:양식|서식)$/; // 마지막에 따로 선 양식·서식, _양식/-양식/_서식/-서식
const HYPHEN_COPY = /\s*[-–]\s*(?:복사본|사본)(?=\s|$)/g; // "- 복사본"/"-복사본"/"- 사본"
const WORD_COPY = /(^|\s)(?:복사본|사본)(?=\s|$)/g; // 따로 선 복사본·사본
const TAIL_COPY = /(?:^|[ _-])(?:복사본|사본)$/; // 마지막 _사본/-사본
const SPACE_COPY = /\s+copy$/; // " copy"
const COPY_OF_PREFIX = /^Copy of\s+/; // "Copy of " 앞머리
const TRAILING_COUNT = new RegExp(`[ \\t]*[(（]\\s*\\d{1,4}\\s*[)）][ \\t]*$`); // 끝의 (3) 중복 번호
const DATE_TAIL = new RegExp(
  `(?:[ _]20\\d{2}${MD}` + // _20261124
    `|[ _]\\d{2}${MD}` + // _261124
    `|[ _-]20\\d{2}-${MDOT}-${DDOT}` + // _/- 2026-11-24
    `|[ _-]\\d{2}-${MDOT}-${DDOT}` + // _/- 26-11-24
    `|(?:[ _-]|\\s*[(（])\\s*20\\d{2}\\.${MDOT}\\.${DDOT}\\s*[)）]?` + // ' '/_/- 2026.11.24, (2026.11.24)
    `)[ \\t]*$`,
);

/** 몸통(확장자 빠진 이름)에서 군더더기를 걷고 정돈한다. */
function cleanBase(base: string): string {
  let s = base;
  for (let i = 0; i < 20; i++) {
    const before = s;
    s = s.replace(LEADING_TAG, '');
    s = s.replace(PAREN_TAG, ' ');
    s = s.replace(PAREN_FORM, ' ');
    s = s.replace(TAIL_FORM, '');
    s = s.replace(HYPHEN_COPY, '');
    s = s.replace(WORD_COPY, '$1');
    s = s.replace(TAIL_COPY, '');
    s = s.replace(SPACE_COPY, '');
    s = s.replace(COPY_OF_PREFIX, '');
    s = s.replace(TRAILING_COUNT, '');
    s = s.replace(DATE_TAIL, '');
    s = s.replace(/[ \t]{2,}/g, ' ').replace(/_{2,}/g, '_'); // 겹친 공백·밑줄 정리
    s = s.replace(/^[\s._-]+|[\s._-]+$/g, ''); // 양 끝의 공백·_·-·. 제거
    if (s === before) break;
  }
  return s;
}

/** 받은 문서 이름에서 군더더기를 걷고 확장자는 그대로 둔다. */
export function tidyName(name: string): string {
  const { base, ext } = splitExt(name);
  const cleaned = cleanBase(base);
  // 몸통이 비면(예: 이름이 (양식)뿐) 건드리지 않은 원래 이름을 돌려준다.
  if (!cleaned || cleaned === base) return name;
  return ext ? `${cleaned}.${ext}` : cleaned;
}

/** 보낼 때 제안하는 이름. 고치지 않았으면 이름을 그대로(확장자만 교체), 고쳤으면
 *  정돈한 뒤 채운 사람 이름을 붙인다(이미 들어 있으면 그대로). ext는 점 없이. */
export function suggestSendName(
  name: string,
  opts: { edited: boolean; person?: string | null; ext?: string },
): string {
  const { base, ext } = splitExt(name);
  const outExt = opts.ext !== undefined ? opts.ext : ext;
  let body: string;
  if (!opts.edited) {
    body = base;
  } else {
    let cleaned = cleanBase(base);
    if (!cleaned) cleaned = base;
    const person = opts.person ?? '';
    if (person && !cleaned.includes(person)) cleaned = `${cleaned}_${person}`;
    body = cleaned;
  }
  const out = outExt ? `${body}.${outExt}` : body;
  // 파일 이름에 못 쓰는 글자는 _로 바꾼다.
  return out.replace(/[/\\:*?"<>|]/g, '_');
}
