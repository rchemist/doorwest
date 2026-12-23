// doc_check의 쪽 배치 점검: 포크 읽기 도구 결과(JSON)를 쪽 번호가 붙은 찾은 것으로 읽는다.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const { headingBreaks, pageProblems } = await import('../src/layout-check.ts');

const wrap = (json) => `<document_content id="ab">\n${JSON.stringify(json)}\n</document_content id="ab">`;

test('check_page_layout 결과에서 쪽 번호와 doc_render 범위(쪽 높이의 %)를 읽는다', () => {
  const content = wrap({ findings: [
    { kind: 'past-bottom', page: 2, message: 'Content runs past.', top: 200, bottom: 1000, pageHeight: 1000 },
    { kind: 'cell-clip', page: 3, message: 'Text does not fit.', top: 412, bottom: 437, pageHeight: 1000 },
    { kind: 'blank-bottom', page: 1, message: 'The bottom 61% is blank.', top: 590, bottom: 950, pageHeight: 1000 },
    { kind: 'heading-alone', page: 4, message: 'other tool kind', top: 0, bottom: 1, pageHeight: 1000 },
    { kind: 'blank-gap', message: 'no page', top: 0, bottom: 1, pageHeight: 1000 },
  ] });
  assert.deepEqual(pageProblems(content), [
    { kind: 'past-bottom', page: 2, message: 'Content runs past.', from: 15, to: 100 },
    { kind: 'cell-clip', page: 3, message: 'Text does not fit.', from: 36, to: 49 },
    { kind: 'blank-bottom', page: 1, message: 'The bottom 61% is blank.', from: 54, to: 100 },
  ]);
  assert.deepEqual(pageProblems('The command tool failed.'), []);
  assert.deepEqual(pageProblems(wrap({ findings: [] })), []);
});

test('check_heading_breaks 결과에서 쪽 번호가 붙은 홀로 남은 제목을 읽는다', () => {
  const content = '<document_content id="ab">\n{"findings":[{"kind":"heading-alone","page":4,"section":0,"paragraph":45,"text":"3.2 개발 방법론","message":"\\"3.2 개발 방법론\\" is the last line of page 4, alone."},{"kind":"other","page":2}]}\n</document_content id="ab">';
  assert.deepEqual(headingBreaks(content), [{
    page: 4,
    message: '"3.2 개발 방법론" is the last line of page 4, alone.',
    where: 'section 0, paragraph 45',
  }]);
  assert.deepEqual(headingBreaks('The command tool failed.'), []);
});
