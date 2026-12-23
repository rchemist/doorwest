// 인쇄·PDF 내보내기(print.ts)의 쪽 규칙. DOM을 쓰지 않아 시험할 수 있다.
//
// 빈 쪽이 나는 길은 하나다. WebKit은 인쇄 쪽을 자를 때 문서 너비(정수 px)에 종이 비율을 곱하고
// 소수를 버린다(A4 문서 793.333×1121.333px → 793×1121px). 쪽 SVG의 높이는 분수 px이고, macOS가
// 요청한 종이를 표준 판형(±1pt)으로 바꾸면 비율이 더 벌어진다. 쪽 상자를 종이 크기 그대로 두면
// 상자가 인쇄 쪽보다 커서 남는 조각이 인쇄 쪽 하나를 차지하고, 뒤따르는 쪽은 그 뒤에 놓여
// 내용, 빈 쪽, 내용, 빈 쪽이 된다(3쪽 문서 → 5쪽). 그래서 상자 높이는 종이보다
// PAGE_BOX_TRIM_PX만큼 낮게 잡는다.
//
// 쪽 나눔 규칙(쪽마다 다른 페이지 이름과 `break-after: page`, app.css)은 원인이 아니다. 종이에
// 딱 맞는 문서(Letter 등)에서는 그 규칙 그대로 빈 쪽이 나지 않는다.

export type PageSizeMm = { widthMm: number; heightMm: number };

/**
 * 쪽 상자가 종이보다 낮은 양(px). 상자가 넘치는 폭(쪽 SVG 높이 − 인쇄 쪽 높이)은 72~1440pt의
 * 정수 pt 쪽 크기에 대입하면(쪽 SVG는 문서 쪽 크기를 정수 pt로 내림해 만든다) 요청한 종이가 그대로
 * 쓰일 때 1.33px 이하이고(종이 비율 2 이하), macOS가 표준 판형으로 바꾸면(각 변 1pt 안) 문서
 * 판형에서 3.33px, 봉투에서 4.33px까지다(설치된 프린터 PPD의 판형 기준). 6px는 각 변 1.8pt까지
 * 바뀌어도 남는다. 두께로 1.6mm라 아래 여백 안이고, SVG는 원래 크기로 그려지므로 이 폭은 종이에
 * 나오지 않는다(app.css `height: auto`).
 */
const PAGE_BOX_TRIM_PX = 6;

function fmt(mm: number): string {
  return Number.isInteger(mm) ? String(mm) : mm.toFixed(3).replace(/0+$/, '').replace(/\.$/, '');
}

/**
 * 한 쪽의 규칙 두 개: `@page`(종이 크기)와 쪽 div(페이지 이름·상자 크기). name은 페이지 이름이자
 * div의 클래스다.
 */
export function pageRules(name: string, size: PageSizeMm): [string, string] {
  const w = `${fmt(size.widthMm)}mm`;
  const h = `${fmt(size.heightMm)}mm`;
  return [
    `@page ${name} { size: ${w} ${h}; margin: 0; }`,
    `.${name} { page: ${name}; width: ${w}; height: calc(${h} - ${PAGE_BOX_TRIM_PX}px); }`,
  ];
}
