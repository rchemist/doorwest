// 보내기 전 점검의 찾기 엔진: 글에서 주민등록번호·외국인등록번호·신분 번호·계좌번호·여권번호를 찾는다.
// DOM·엔진과 무관한 순수 함수라 node 시험이 바로 읽는다. 전화번호는 서류에 필요하므로 찾지 않는다.
// 오탐을 줄이려고 번호마다 근거를 요구한다: 주민번호는 생년월일 + 검증 숫자, 계좌는 은행·"계좌" 말 근처,
// 여권은 "여권" 근처. 다른 나라 번호도 화면 언어와 상관없이 늘 함께 찾는다: 검증 숫자가 있으면 문맥 없이,
// 없으면 그 나라 말(앞 30자·뒤 12자)이 있을 때만.
import { t } from './i18n.ts';
export type PiiKind = 'rrn' | 'frn' | 'nid' | 'account' | 'passport';
export type PiiFinding = { kind: PiiKind; start: number; end: number; text: string };

// 찾기 로직이 쓰는 정규식·은행 목록은 한국어 문서용 그대로. 여기 라벨만 화면·시트에 보인다.
export const PII_LABEL: Record<PiiKind, string> = { rrn: t("주민등록번호"), frn: t("외국인등록번호"), nid: t("신분 번호"), account: t("계좌번호"), passport: t("여권번호") };

const daysIn = (y: number, m: number) => (m === 2 ? ((y % 4 === 0 && y % 100 !== 0) || y % 400 === 0 ? 29 : 28) : [4, 6, 9, 11].includes(m) ? 30 : 31);

/** 앞 6자리가 실제 있는 생년월일인지(7번째 숫자로 세기를 정한다). */
function validBirth(yymmdd: string, g: number): boolean {
  const yy = Number(yymmdd.slice(0, 2)), m = Number(yymmdd.slice(2, 4)), d = Number(yymmdd.slice(4, 6));
  const century = g === 1 || g === 2 || g === 5 || g === 6 ? 1900 : g === 3 || g === 4 || g === 7 || g === 8 ? 2000 : 1800;
  return m >= 1 && m <= 12 && d >= 1 && d <= daysIn(century + yy, m);
}

/** 주민등록번호 검증 숫자(13번째)가 맞는지. */
export function rrnChecksum(d13: string): boolean {
  const w = [2, 3, 4, 5, 6, 7, 8, 9, 2, 3, 4, 5];
  let s = 0;
  for (let i = 0; i < 12; i++) s += Number(d13[i]) * w[i];
  return (11 - (s % 11)) % 10 === Number(d13[12]);
}

const RRN = /(?<!\d)(\d{6})[-\s]?([1-8]\d{6})(?!\d)/g;
const BANKS = '국민|신한|우리|하나|농협|기업|카카오뱅크|토스뱅크|케이뱅크|SC제일|제일|씨티|우체국|새마을|신협|수협|산업|부산|대구|광주|전북|경남|제주|IBK|KB|NH';
const ACCOUNT_CTX = new RegExp(`(?:${BANKS}|계좌|입금|송금|예금주|환급)`);
const ACCOUNT = /(?<![\d-])(?:\d{2,6}(?:-\d{2,8}){1,3}|\d{10,14})(?![\d-])/g;
const PASSPORT = /(?<![A-Z0-9])[MSROD](?:\d{8}|\d{3}[A-Z]\d{4})(?![A-Z0-9])/g;
// 계좌 문맥 말(다른 나라): 기존 은행·"계좌" 말과 함께 본다. 정규식 리터럴이라 i18n 검사 대상이 아니다.
const ACCOUNT_CTX_EXTRA = /account|konto|cuenta|compte|conta|口座|账户|帳戶|账号|帳號|tài khoản|số TK/i;

// ── 다른 나라 번호: 검증 숫자로 확인(문맥 없이 잡는다) ──
const CN_ID = /(?<!\d)\d{17}[\dXx](?!\d)/g;
const TW_ID = /(?<![A-Z0-9])[A-Z][12]\d{8}(?![A-Z0-9])/g;
const ES_DNI = /(?<![A-Z0-9])\d{8}[A-Z](?![A-Z0-9])/g;
const ES_NIE = /(?<![A-Z0-9])[XYZ]\d{7}[A-Z](?![A-Z0-9])/g;
const BR_CPF = /(?<!\d)\d{3}\.\d{3}\.\d{3}-\d{2}(?!\d)/g;
const IBAN = /(?<![A-Z0-9])[A-Z]{2}\d{2}(?:[ ]?[A-Z0-9]{4}){2,7}(?:[ ]?[A-Z0-9]{1,3})?(?![A-Z0-9])/g;
const IBAN_LEN: Record<string, number> = { DE: 22, FR: 27, ES: 24, PT: 25, IT: 27, NL: 18, BE: 16, AT: 20, CH: 21, GB: 22 };

// ── 다른 나라 번호: 문맥이 있을 때만(앞 30자 또는 뒤 12자) ──
const SSN = /(?<!\d)\d{3}-\d{2}-\d{4}(?!\d)/g;
const SSN_CTX = /SSN|Social Security/i;
const MY_NUMBER = /(?<!\d)\d{4}[ -]?\d{4}[ -]?\d{4}(?!\d)/g;
const MY_NUMBER_CTX = /マイナンバー|個人番号/;
const VN_ID = /(?<!\d)\d{12}(?!\d)/g;
const VN_CTX = /CCCD|CMND|Căn cước|căn cước|số định danh/i;
const NIR = /(?<![A-Z0-9])[12]\s?\d{2}\s?\d{2}\s?(?:\d{2}|2A|2B)\s?\d{3}\s?\d{3}\s?\d{2}(?![A-Z0-9])/g;
const NIR_CTX = /sécurité sociale|securite sociale|NIR|n° SS/i;
const STEUER_ID = /(?<!\d)\d{11}(?!\d)/g;
const STEUER_CTX = /Steuer-ID|Steuerliche Identifikationsnummer|IdNr/i;
// 다른 나라 여권 8~9자(숫자 1개 이상): 앞 30자 안에 그 나라 말이 있을 때만. "여권"은 기존 한국 규칙만 쓴다.
const PASSPORT_GEN = /(?<![A-Z0-9])[A-Z0-9]{8,9}(?![A-Z0-9])/g;
const PASSPORT_GEN_CTX = /passport|reisepass|pasaporte|passeport|passaporte|パスポート|旅券|护照|護照|hộ chiếu/i;

/** 중국 居民身份证: ISO 7064 MOD 11-2 검증 + 생년월일(YYYYMMDD) 유효. */
function cnChecksum(s18: string): boolean {
  const w = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
  let sum = 0;
  for (let i = 0; i < 17; i++) sum += Number(s18[i]) * w[i];
  const map = ['1', '0', 'X', '9', '8', '7', '6', '5', '4', '3', '2'];
  if (map[sum % 11] !== s18[18 - 1].toUpperCase()) return false;
  const y = Number(s18.slice(6, 10)), m = Number(s18.slice(10, 12)), d = Number(s18.slice(12, 14));
  return y >= 1800 && y <= 2100 && m >= 1 && m <= 12 && d >= 1 && d <= daysIn(y, m);
}

/** 대만 身分證: 앞 글자 표(A=10 … I=34·O=35·W=32·X=30·Y=31·Z=33) + 가중합 10 나눔. */
function twChecksum(s10: string): boolean {
  const v: Record<string, number> = {
    A: 10, B: 11, C: 12, D: 13, E: 14, F: 15, G: 16, H: 17, I: 34, J: 18,
    K: 19, L: 20, M: 21, N: 22, O: 35, P: 23, Q: 24, R: 25, S: 26, T: 27,
    U: 28, V: 29, W: 32, X: 30, Y: 31, Z: 33,
  };
  const code = v[s10[0]];
  if (code === undefined) return false;
  const ds = [Math.floor(code / 10), code % 10, ...[...s10.slice(1)].map(Number)];
  const w = [1, 9, 8, 7, 6, 5, 4, 3, 2, 1, 1];
  return ds.reduce((s, d, i) => s + d * w[i], 0) % 10 === 0;
}

/** 스페인 DNI·NIE: 23 나눔 나머지로 끝 글자(TRWAGMYFPDXBNJZSQVHLCKE) 확인. NIE는 XYZ를 012로. */
function esChecksum(s: string): boolean {
  const letters = 'TRWAGMYFPDXBNJZSQVHLCKE';
  const n = /^[XYZ]/.test(s) ? { X: '0', Y: '1', Z: '2' }[s[0]] + s.slice(1, 8) : s.slice(0, 8);
  return letters[Number(n) % 23] === s[s.length - 1];
}

/** 브라질 CPF: 점·줄표 꼴만, 같은 숫자 11개 거부, 두 검증 숫자. */
function cpfChecksum(d11: string): boolean {
  if (/^(\d)\1{10}$/.test(d11)) return false;
  const d = [...d11].map(Number);
  const c1 = [10, 9, 8, 7, 6, 5, 4, 3, 2].reduce((s, w, i) => s + d[i] * w, 0) % 11;
  if ((c1 < 2 ? 0 : 11 - c1) !== d[9]) return false;
  const c2 = [11, 10, 9, 8, 7, 6, 5, 4, 3, 2].reduce((s, w, i) => s + d[i] * w, 0) % 11;
  return (c2 < 2 ? 0 : 11 - c2) === d[10];
}

/** IBAN: 나라별 길이 + mod 97 = 1. */
function ibanValid(raw: string): boolean {
  const s = raw.replace(/ /g, '');
  if (IBAN_LEN[s.slice(0, 2)] !== s.length) return false;
  const rearr = s.slice(4) + s.slice(0, 4);
  let r = 0;
  for (const ch of rearr) {
    const v = ch >= 'A' ? String(ch.charCodeAt(0) - 55) : ch;
    for (const c of v) r = (r * 10 + Number(c)) % 97;
  }
  return r === 1;
}

/** 미국 SSN 모양이 금지 구간(000·666·9xx 시작, 가운데 00, 끝 0000)이 아닌지. */
function ssnOk(s: string): boolean {
  const [a, b, c] = s.split('-');
  return a !== '000' && a !== '666' && a[0] !== '9' && b !== '00' && c !== '0000';
}

/** 일본 マイナンバー: 오른쪽부터 2~7·2~6 가중합, 11 나눔 나머지. */
function myNumberChecksum(d12: string): boolean {
  let sum = 0;
  for (let n = 1; n <= 11; n++) sum += Number(d12[11 - n]) * (n <= 6 ? n + 1 : n - 5);
  const r = sum % 11;
  return (r <= 1 ? 0 : 11 - r) === Number(d12[11]);
}

/** 프랑스 NIR: 키(뒤 2자리) = 97 − (앞 13자리 mod 97). 코르스 2A·2B는 19·18로. */
function nirOk(match: string): boolean {
  const s = match.replace(/\s/g, '');
  const key = s.slice(-2), head = s.slice(0, -2).replace('2A', '19').replace('2B', '18');
  return 97 - (Number(head) % 97) === Number(key);
}

/** 독일 Steuer-ID: ISO 7064 MOD 11,10. */
function steuerChecksum(d11: string): boolean {
  let p = 10;
  for (let i = 0; i < 10; i++) {
    let s = (Number(d11[i]) + p) % 10;
    if (s === 0) s = 10;
    p = (s * 2) % 11;
  }
  return (11 - p === 10 ? 0 : 11 - p) === Number(d11[10]);
}

const near = (text: string, start: number, end: number, re: RegExp, before = 30, after = 12) =>
  re.test(text.slice(Math.max(0, start - before), start)) || re.test(text.slice(end, end + after));

/** 글에서 개인정보 번호를 모두 찾는다. 같은 자리는 한 번만(검증 숫자 있는 번호 → 문맥 번호 → 계좌 순). */
export function findPii(text: string): PiiFinding[] {
  const out: PiiFinding[] = [];
  const taken = (s: number, e: number) => out.some((f) => s < f.end && e > f.start);
  const push = (kind: PiiKind, m: RegExpMatchArray) => {
    const s = m.index!, e = s + m[0].length;
    if (!taken(s, e)) out.push({ kind, start: s, end: e, text: m[0] });
  };
  for (const m of text.matchAll(RRN)) {
    const g = Number(m[2][0]);
    const digits = m[1] + m[2];
    if (!validBirth(m[1], g)) continue;
    const foreign = g >= 5;
    // 주민번호는 검증 숫자가 맞아야 한다. 외국인등록번호는 2020년 뒤 번호에 검증 숫자가 없어 생년월일만 본다.
    if (!foreign && !rrnChecksum(digits)) continue;
    out.push({ kind: foreign ? 'frn' : 'rrn', start: m.index!, end: m.index! + m[0].length, text: m[0] });
  }
  // 검증 숫자로 확인되는 번호: 문맥 없이 잡는다.
  for (const m of text.matchAll(CN_ID)) if (cnChecksum(m[0])) push('nid', m);
  for (const m of text.matchAll(TW_ID)) if (twChecksum(m[0])) push('nid', m);
  for (const m of text.matchAll(ES_DNI)) if (esChecksum(m[0])) push('nid', m);
  for (const m of text.matchAll(ES_NIE)) if (esChecksum(m[0])) push('nid', m);
  for (const m of text.matchAll(BR_CPF)) if (cpfChecksum(m[0].replace(/\D/g, ''))) push('nid', m);
  for (const m of text.matchAll(IBAN)) if (ibanValid(m[0])) push('account', m);
  // 문맥이 있어야 잡는 번호.
  for (const m of text.matchAll(SSN)) {
    const s = m.index!, e = s + m[0].length;
    if (ssnOk(m[0]) && near(text, s, e, SSN_CTX)) push('nid', m);
  }
  for (const m of text.matchAll(MY_NUMBER)) {
    const s = m.index!, e = s + m[0].length;
    if (myNumberChecksum(m[0].replace(/[^0-9]/g, '')) && near(text, s, e, MY_NUMBER_CTX)) push('nid', m);
  }
  for (const m of text.matchAll(VN_ID)) {
    const s = m.index!, e = s + m[0].length;
    if (near(text, s, e, VN_CTX)) push('nid', m);
  }
  for (const m of text.matchAll(NIR)) {
    const s = m.index!, e = s + m[0].length;
    if (nirOk(m[0]) && near(text, s, e, NIR_CTX)) push('nid', m);
  }
  for (const m of text.matchAll(STEUER_ID)) {
    const s = m.index!, e = s + m[0].length;
    if (steuerChecksum(m[0]) && near(text, s, e, STEUER_CTX)) push('nid', m);
  }
  for (const m of text.matchAll(PASSPORT)) {
    const s = m.index!, e = s + m[0].length;
    if (near(text, s, e, /여권/)) push('passport', m);
  }
  for (const m of text.matchAll(PASSPORT_GEN)) {
    const s = m.index!, e = s + m[0].length;
    // 숫자가 하나도 없으면 그냥 단어다. 앞 30자 안에 그 나라 말(한국 "여권" 제외)이 있을 때만.
    if (/\d/.test(m[0]) && PASSPORT_GEN_CTX.test(text.slice(Math.max(0, s - 30), s))) push('passport', m);
  }
  for (const m of text.matchAll(ACCOUNT)) {
    const s = m.index!, e = s + m[0].length;
    const n = m[0].replace(/\D/g, '').length;
    if (n < 10 || n > 14 || taken(s, e)) continue;
    if (/^0(?:1\d|2|[3-6]\d)/.test(m[0]) && n <= 11) continue; // 전화번호 모양
    if (/^\d{4}-\d{2}-\d{2}$/.test(m[0])) continue; // 날짜
    if (near(text, s, e, ACCOUNT_CTX) || near(text, s, e, ACCOUNT_CTX_EXTRA)) out.push({ kind: 'account', start: s, end: e, text: m[0] });
  }
  return out.sort((a, b) => a.start - b.start);
}

/** 가린 모양. 주민·외국인등록번호는 뒷자리 첫 숫자만 두고, 신분 번호·계좌·여권은 끝 4자만 남긴다. 자릿수와 구분 기호는 그대로. */
export function maskPii(f: PiiFinding): string {
  const chars = [...f.text];
  const idx = chars.map((c, i) => (/[0-9A-Za-z]/.test(c) ? i : -1)).filter((i) => i >= 0);
  const keepHead = f.kind === 'rrn' || f.kind === 'frn' ? 7 : 0; // 앞 6 + 뒷자리 첫 숫자
  const keepTail = f.kind === 'account' || f.kind === 'nid' ? 4 : f.kind === 'passport' ? 0 : 0;
  const hideFrom = f.kind === 'passport' ? 1 : keepHead;
  idx.forEach((ci, n) => {
    const hide = f.kind === 'account' || f.kind === 'nid' ? n < idx.length - keepTail : n >= hideFrom;
    if (hide) chars[ci] = '*';
  });
  return chars.join('');
}

/** 글 안의 번호를 모두 가린 글(HWP·Office 글자 가린 사본용). */
export function maskText(text: string, findings = findPii(text)): string {
  let out = '', pos = 0;
  for (const f of findings) { out += text.slice(pos, f.start) + maskPii(f); pos = f.end; }
  return out + text.slice(pos);
}
