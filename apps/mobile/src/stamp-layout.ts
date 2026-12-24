// 이름 도장 글자 배치. 화면·글꼴과 무관한 순수 계산이라 node 시험이 바로 읽는다.
// 좌표는 도장 그림 한 변을 1로 본 단위 좌표. 글자는 전통대로 오른쪽 열에서 왼쪽 열, 위에서 아래로 읽는다.
export type StampShape = 'round' | 'square';
export type StampCell = { ch: string; cx: number; cy: number; size: number };

export const STAMP_RED = '#D0302B';
/** 도장 이름으로 쓰는 최대 글자 수. */
export const STAMP_MAX = 4;

/** 영문 도장 이름의 최대 글자 수(공백 포함). */
export const STAMP_LATIN_MAX = 20;
const HANGUL = /\p{Script=Hangul}/u;
const HAN = /\p{Script=Han}/u;

/** 한글·한자가 없고 영문·숫자만 있으면 영문 이름으로 본다(가로 도장). */
export function isLatinName(raw: string): boolean {
  return /[\p{Script=Latin}0-9]/u.test(raw) && !HANGUL.test(raw) && !HAN.test(raw);
}

/** 도장으로 만들 수 없는 글자(라틴·한글·한자 밖의 글자: 가나·키릴·태국어 등). 중복 없이 나온 순서대로.
 *  이런 이름은 도장을 만들지 않고 손글씨 서명을 권한다. */
export function stampUnsupported(raw: string): string[] {
  const out: string[] = [];
  for (const c of raw.normalize('NFC')) {
    if (!/\p{L}/u.test(c) || /[\p{Script=Latin}\p{Script=Hangul}\p{Script=Han}]/u.test(c)) continue;
    if (!out.includes(c)) out.push(c);
  }
  return out;
}

/** 입력을 도장 이름으로 다듬는다. 한글·한자 이름은 공백·기호를 걷고 앞 4자, 영문 이름은 단어 사이 공백만 남기고 20자까지. */
export function stampName(raw: string): string {
  const norm = raw.normalize('NFC');
  if (isLatinName(norm)) {
    return norm.replace(/[^\p{Script=Latin}0-9 .'-]/gu, ' ').replace(/\s+/g, ' ').trim().slice(0, STAMP_LATIN_MAX).trim();
  }
  const chars = [...norm].filter((c) => /[\p{Script=Hangul}\p{Script=Han}A-Za-z0-9]/u.test(c));
  return chars.slice(0, STAMP_MAX).join('');
}

/** 영문 이름을 한 줄 또는 두 줄로 나눈다(대문자). 8자 이하는 한 줄, 아니면 글자 수가 비슷한 두 줄. */
export function latinLines(name: string): string[] {
  const text = stampName(name).toUpperCase();
  const words = text.split(' ').filter(Boolean);
  if (words.length <= 1 || text.length <= 8) return words.length ? [words.join(' ')] : [];
  let best = 1, gap = Infinity;
  for (let i = 1; i < words.length; i++) {
    const g = Math.abs(words.slice(0, i).join(' ').length - words.slice(i).join(' ').length);
    if (g < gap) { gap = g; best = i; }
  }
  return [words.slice(0, best).join(' '), words.slice(best).join(' ')];
}

/** 글자가 놓일 정사각 칸의 한 변(테두리 안쪽). 원은 안쪽 정사각형에 들어가게 더 작다. */
export const boxSide = (shape: StampShape) => (shape === 'round' ? 0.58 : 0.72);

export function layoutStamp(name: string, shape: StampShape): StampCell[] {
  const chars = [...stampName(name)];
  // 세 글자 이름은 전통대로 끝에 '인'(한자뿐이면 '印')을 붙여 네 칸을 채운다(길건호 → 길건호인).
  if (chars.length === 3) chars.push(chars.some((c) => HAN.test(c)) && !chars.some((c) => HANGUL.test(c)) ? '印' : '인');
  const n = chars.length;
  const b = boxSide(shape);
  const m = 0.5; // 중심
  if (n === 0) return [];
  if (n === 1) return [{ ch: chars[0], cx: m, cy: m, size: b * 0.9 }];
  const s = b / 2; // 열·행 하나의 크기
  const right = m + s / 2, left = m - s / 2;
  const top = m - s / 2, bottom = m + s / 2;
  const size = s * 0.96;
  if (n === 2) return [
    { ch: chars[0], cx: right, cy: m, size },
    { ch: chars[1], cx: left, cy: m, size },
  ];
  return [
    { ch: chars[0], cx: right, cy: top, size },
    { ch: chars[1], cx: right, cy: bottom, size },
    { ch: chars[2], cx: left, cy: top, size },
    { ch: chars[3], cx: left, cy: bottom, size },
  ];
}

/** 문서에 놓을 도장 폭(mm). */
export const STAMP_WIDTH_MM = 16;
