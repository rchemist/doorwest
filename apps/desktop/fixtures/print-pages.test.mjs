// 인쇄 쪽 규칙(print-pages.ts): 쪽 상자가 인쇄 쪽보다 크면 남는 조각이 인쇄 쪽 하나를 차지해 PDF·인쇄에
// 빈 쪽이 낀다.
// 깨지는 것: 상자 높이를 종이와 같게 두거나 5px 이하로만 낮추면 실패한다(상자가 인쇄 쪽을 넘친다).
// 종이 크기(@page)를 줄이거나 상자 폭까지 줄여도 실패한다.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { pageRules } from '../src/print-pages.ts';

// 규칙의 `속성: 값`에서 길이(mm)를 읽는다. size는 두 길이, width는 한 길이다.
// 값이 그 꼴이 아니면(예: width에 두 길이 → 브라우저가 선언을 버린다) null을 돌려준다.
function lengths(rule, property, count) {
  const found = rule.match(new RegExp(`${property}:\\s*${Array(count).fill('([\\d.]+)mm').join('\\s+')};`));
  return found ? found.slice(1).map(Number) : null;
}

// 쪽 div의 `height: calc(<종이 높이>mm - <n>px)`. 종이 높이(mm)와 n(px)을 돌려주고, 그 꼴이 아니면 null.
function boxHeight(rule) {
  const found = rule.match(/height:\s*calc\(([\d.]+)mm\s*-\s*(\d+)px\);/);
  return found ? [Number(found[1]), Number(found[2])] : null;
}

test('쪽 상자는 종이보다 몇 px 낮아서 인쇄 쪽을 넘치지 않는다', () => {
  // WebKit의 인쇄 쪽 높이는 문서 너비(정수 px)에 종이 비율을 곱하고 소수를 버린 값이라 쪽 SVG(분수 px)보다
  // 낮고, macOS가 요청한 종이를 표준 판형으로 바꾸면 더 낮아진다. 정수 pt 쪽 크기 전부에 대입한 넘침은
  // 종이가 그대로 쓰이면 1.33px(종이 비율 2 이하), 표준 판형(각 변 1pt 안)으로 바뀌면 문서 3.33px·봉투
  // 4.33px까지다.
  // 그보다 많이(5px 초과) 줄여야 하고, 종이 아래쪽을 필요 이상으로 잘라 내지 않으려면 10px 미만이어야 한다.
  const sizes = [
    { widthMm: 210, heightMm: 297 },
    { widthMm: 297, heightMm: 210 },
    { widthMm: 215.9, heightMm: 279.4 },
    { widthMm: 209.903, heightMm: 296.686 },
  ];
  for (const size of sizes) {
    const label = `${size.widthMm}x${size.heightMm}`;
    const [paper, box] = pageRules('dw-page-1', size);
    // 종이는 문서 쪽 크기 그대로다. 줄이는 것은 상자 높이뿐이다.
    assert.deepEqual(lengths(paper, 'size', 2), [size.widthMm, size.heightMm], `${label}: @page size`);
    assert.deepEqual(lengths(box, 'width', 1), [size.widthMm], `${label}: 상자 폭`);
    const height = boxHeight(box);
    assert.ok(height, `${label}: height: calc(<mm> - <px>)`);
    assert.deepEqual([height[0], Number.isInteger(height[1])], [size.heightMm, true], `${label}: 높이는 종이 높이에서 정수 px를 뺀 값`);
    assert.ok(height[1] > 5 && height[1] < 10, `${label}: ${height[1]}px`);
  }
});
