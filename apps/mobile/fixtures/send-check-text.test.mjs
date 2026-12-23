// 보내기 전 점검: 쪽 SVG 글자를 이을 때 줄·칸 경계를 지켜, 문단 끝 번호가 다음 줄 숫자와 붙어 놓치지 않는다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { svgPageText } = await import(join(app, 'src/send-check.ts'));
const { findPii } = await import(join(app, 'src/pii-find.ts'));

// 합성 번호(가짜, 검증 숫자 일치).
const RRN = '9001011234568';
const glyphs = (s, x0, y, size = 13.33) =>
  [...s].map((ch, i) => `<text x="${x0 + i * size * 0.6}" y="${y}" font-size="${size}">${ch}</text>`).join('');

test('a number at the end of a paragraph is found when the next line starts with digits', () => {
  const svg = `<svg>${glyphs('주민등록번호:' + RRN, 100, 530)}${glyphs('2026년 12월 18일', 100, 572)}</svg>`;
  const text = svgPageText(svg);
  assert.equal(text.split('\n').length, 2);
  assert.deepEqual(findPii(text).map((f) => f.kind), ['rrn']);
});

test('glyphs of one line are joined without spaces, far apart cells get a space', () => {
  const svg = `<svg>${glyphs('900101', 100, 50)}${glyphs('1234568', 100 + 6 * 8, 50)}${glyphs('2026', 400, 50)}</svg>`;
  assert.equal(svgPageText(svg), '9001011234568 2026');
  assert.equal(findPii(svgPageText(svg)).length, 1);
});

test('escaped characters are decoded', () => {
  assert.equal(svgPageText(`<svg>${glyphs('a', 10, 10)}<text x="18" y="10" font-size="13.33">&amp;</text></svg>`), 'a&');
});
