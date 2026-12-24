import { test } from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register(
  'data:text/javascript,export async function resolve(s,c,n){try{return await n(s,c)}catch(e){if(s.startsWith("."))return n(s+".ts",c);throw e}}',
);
Object.defineProperty(globalThis, 'navigator', { value: { language: 'ko-KR' }, configurable: true });
const { placeLabel, split, kindLabel, parseHits, pickHit, searchTerms } = await import('../src/compare-text.ts');

test('places read as a person would say them', () => {
  assert.equal(placeLabel({ area: 'body', page: 3, table: 1, row: 2, column: 2 }), '3쪽, 표 1, 2행 2열');
  assert.equal(placeLabel({ area: 'body', page: 1 }), '1쪽, 본문');
  assert.equal(placeLabel({ area: 'body', paragraph: 4 }), '본문, 4번째 문단');
  assert.equal(placeLabel({ area: 'sheet', sheet: '예산', cell: 'B7' }), '예산 시트 B7');
  assert.equal(placeLabel({ area: 'notes', slide: 2 }), '슬라이드 2, 슬라이드 노트');
  assert.equal(kindLabel('removed'), '지움');
});

test('only the changed words are marked, by UTF-16 offsets', () => {
  const parts = split({ text: '10일, 참여 200명', spans: [[0, 2], [8, 11]] });
  assert.deepEqual(
    parts.map((p) => (p.marked ? `[${p.text}]` : p.text)).join(''),
    '[10]일, 참여 [200]명',
  );
  assert.deepEqual(split({ text: '그대로', spans: [] }), [{ text: '그대로', marked: false }]);
});

const hit = (paragraph, charOffset, context, inTable = false) => ({ section: 0, paragraph, charOffset, inTable, context });
const day = { text: '일시: 10월 17일 토요일', spans: [[8, 10]] };

test('a change is searched by its word, then by the words around it', () => {
  assert.deepEqual(searchTerms(day), ['17', '일시: 10월 17일 토요일']);
  assert.deepEqual(searchTerms({ text: '첫 줄\n둘째 줄', spans: [[4, 6]] }), ['둘째', '둘째 줄']);
  assert.deepEqual(searchTerms({ text: '지운 뒤 남은 글', spans: [] }), ['지운 뒤 남은 글']);
  const long = searchTerms({ text: `${'가'.repeat(300)} 바뀜 ${'나'.repeat(300)}`, spans: [[301, 303]] });
  assert.ok(long.every((term) => term.length <= 80 && term.includes('바뀜')));
});

test('the match in the changed paragraph is picked, not the first one', () => {
  const hits = [hit(1, 0, '17쪽'), hit(4, 1, '17'), hit(4, 8, '일시: 10월 17일 토요일')];
  assert.equal(pickHit(hits, { area: 'body', section: 1, paragraph: 5 }, day), 3);
  assert.equal(pickHit(hits, { area: 'body', section: 1, paragraph: 9 }, day), null);
  assert.equal(pickHit(hits, { area: 'header', section: 1, paragraph: 5 }, day), null);
});

test('a table cell is picked only when one cell fits', () => {
  const place = { area: 'body', section: 1, paragraph: 3, table: 1, row: 2, column: 2 };
  const side = { text: '250명', spans: [[0, 3]] };
  assert.equal(pickHit([hit(2, 0, '250원', true), hit(2, 0, '250명', true)], place, side), 2);
  assert.equal(pickHit([hit(2, 0, '250명', true), hit(2, 0, '250명', true), hit(2, 9, '250명', true)], place, side), null);
});

test('hits are read from the wrapped answer', () => {
  assert.deepEqual(parseHits('<document_content id="a">\n{"hits":[]}\n</document_content id="a">'), []);
  assert.equal(parseHits(`<d>\n${JSON.stringify({ hits: [hit(0, 0, '가')] })}\n</d>`).length, 1);
  assert.deepEqual(parseHits('broken'), []);
});
