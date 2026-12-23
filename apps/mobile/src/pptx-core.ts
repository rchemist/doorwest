// 도어웨스트 자체 PPTX 엔진(crates/dw-pptx, Rust → wasm)의 웹뷰 쪽 입구.
// wasm은 둘이다(scripts/build-dw-pptx.mjs가 prebuild·predev에서 gen/ 아래에 만든다):
//   core   gen/dw-pptx/          항상 불러온다. 열기·글자·표·고치기·저장(차트 없음)
//   charts gen/dw-pptx-charts/   슬라이드에 차트가 있을 때만 늦게 불러온다(동적 import라 번들도 따로 나뉜다)
// 화면 연결은 office-pptx.ts가 맡는다.
import init, * as core from '../gen/dw-pptx/dw_pptx.js';
import wasmUrl from '../gen/dw-pptx/dw_pptx_bg.wasm?url';

export type PptxCore = typeof core;
export type PptxChartsModule = typeof import('../gen/dw-pptx-charts/dw_pptx_charts.js');

let ready: Promise<PptxCore> | null = null;
let chartsReady: Promise<PptxChartsModule> | null = null;

/** core wasm을 한 번만 불러온다. 실패하면 다음 호출에서 다시 시도한다. */
export function loadPptxCore(): Promise<PptxCore> {
  ready ??= init({ module_or_path: wasmUrl }).then(() => core).catch((e) => { ready = null; throw e; });
  return ready;
}

/** 차트 wasm을 한 번만 불러온다. 차트가 없는 덱에서는 부르지 않는다(`PptxDeck.slide_chart_count(i) > 0`일 때만). */
export function loadPptxCharts(): Promise<PptxChartsModule> {
  chartsReady ??= (async () => {
    const [mod, { default: url }] = await Promise.all([
      import('../gen/dw-pptx-charts/dw_pptx_charts.js'),
      import('../gen/dw-pptx-charts/dw_pptx_charts_bg.wasm?url'),
    ]);
    await mod.default({ module_or_path: url });
    return mod;
  })().catch((e) => { chartsReady = null; throw e; });
  return chartsReady;
}
