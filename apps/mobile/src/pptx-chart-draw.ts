// 차트 wasm(crates/dw-pptx/src/chart, PptxCharts)이 좌표까지 끝내 준 차트 하나를 Canvas 2D로 그린다.
// 입력은 `out::to_json`이다: `{"w","h","plot","items":[…]}`, 항목 `t`는 rect·path·text·skip.
// 좌표는 차트 틀의 왼쪽 위가 원점인 슬라이드 px다(pptx-draw.ts `drawChart`가 그 격자를 맞춰 준다).
// 글자는 잴 때 쓴 CSS font 문자열 그대로 그린다. 그리지 못한 것은 `onSkip`으로 알린다.

type Rgba = [number, number, number, number];
type Stroke = { color: Rgba; width: number; dash: number[]; round: boolean };
export type ChartItem =
  | { t: 'rect'; x: number; y: number; w: number; h: number; fill: Rgba | null; stroke: Stroke | null }
  | { t: 'path'; d: string; fill: Rgba | null; stroke: Stroke | null }
  | { t: 'text'; x: number; y: number; text: string; font: string; size: number; color: Rgba; align: 'left' | 'center' | 'right'; rot: number; width: number }
  | { t: 'skip'; reason: string };
export interface ChartLayout {
  w: number;
  h: number;
  plot: [number, number, number, number] | null;
  items: ChartItem[];
}
/** 슬라이드 하나의 차트 목록(`PptxCharts.layout_slide`)의 항목. `id`는 도형 번호다. */
export interface ChartEntry {
  id: number;
  x: number;
  y: number;
  w: number;
  h: number;
  chart: ChartLayout;
}

const css = (c: Rgba): string => `rgba(${c[0]},${c[1]},${c[2]},${c[3]})`;

function paint(ctx: CanvasRenderingContext2D, fill: Rgba | null, stroke: Stroke | null, path?: Path2D, rect?: [number, number, number, number]): void {
  if (fill) {
    ctx.fillStyle = css(fill);
    if (path) ctx.fill(path);
    else if (rect) ctx.fillRect(...rect);
  }
  if (stroke && stroke.width > 0) {
    ctx.strokeStyle = css(stroke.color);
    ctx.lineWidth = stroke.width;
    ctx.setLineDash(stroke.dash);
    ctx.lineCap = stroke.round ? 'round' : 'butt';
    ctx.lineJoin = stroke.round ? 'round' : 'miter';
    if (path) ctx.stroke(path);
    else if (rect) ctx.strokeRect(...rect);
    ctx.setLineDash([]);
  }
}

/** 차트 하나를 `ctx`에 그린다. 끝나면 격자·정렬 같은 상태는 부르기 전으로 돌린다. */
export function drawChartLayout(ctx: CanvasRenderingContext2D, chart: ChartLayout, onSkip?: (reason: string) => void): void {
  ctx.save();
  try {
    for (const it of chart.items) {
      if (it.t === 'rect') paint(ctx, it.fill, it.stroke, undefined, [it.x, it.y, it.w, it.h]);
      else if (it.t === 'path') paint(ctx, it.fill, it.stroke, new Path2D(it.d));
      else if (it.t === 'text') {
        ctx.save();
        ctx.font = it.font;
        ctx.fillStyle = css(it.color);
        ctx.textAlign = it.align;
        ctx.textBaseline = 'alphabetic';
        ctx.translate(it.x, it.y);
        if (it.rot) ctx.rotate((it.rot * Math.PI) / 180);
        ctx.fillText(it.text, 0, 0);
        ctx.restore();
      } else onSkip?.(`chart:${it.reason}`);
    }
  } finally {
    ctx.restore();
  }
}

/** 차트 목록에서 도형 번호 `id`의 차트(같은 번호가 없으면 `index`번째). */
export function pickChart(list: ChartEntry[], id: number, index: number): ChartEntry | undefined {
  return list.find((c) => c.id === id) ?? list[index];
}
