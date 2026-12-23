// PPTX 엔진(crates/dw-pptx)의 글자 폭 측정기: Rust 쪽 `Measurer` 인터페이스의 웹뷰 구현.
// 그리는 글꼴과 재는 글꼴이 같아야 하므로 폭은 그리기와 같은 캔버스(fillText)가 잰다.
// Rust는 글상자 하나를 배치할 때 글꼴마다 `widths`를 한 번만 부른다(조각을 NUL로 이어 붙여 넘긴다. XML에 NUL은 못 들어간다).
// 한글 음절·CJK 문자는 커닝이 없으므로 글자 하나 폭을 캐시해 더해 낸다. 나머지는 조각 통째로 재고 캐시한다.

export interface PptxMeasurer {
  /** `[ascent, descent]` px. 줄 상자 높이 = 합. */
  metrics(css: string): Float32Array;
  /** `joined`는 조각들을 NUL(`\u0000`)로 이은 것. 조각마다 폭(px)을 같은 순서로 돌려준다. */
  widths(css: string, joined: string): Float32Array;
  /** 글꼴을 새로 불러온 뒤(폭이 달라질 수 있다) 캐시를 비운다. */
  reset(): void;
}

type Ctx = Pick<CanvasRenderingContext2D, 'font' | 'measureText'> & { fontKerning?: string; letterSpacing?: string };

// 커닝·합자가 없는 문자군: 한글 음절, 한글 자모, 한자, 가나, 전각 기호.
const FIXED = /^[\u1100-\u11ff\u3040-\u30ff\u3130-\u318f\u3400-\u4dbf\u4e00-\u9fff\uac00-\ud7af\uf900-\ufaff\uff00-\uffef]$/;
const MAX_ENTRIES = 60000;

function pxOf(css: string): number {
  const m = /([\d.]+)px/.exec(css);
  return m ? parseFloat(m[1]) : 16;
}

export function createMeasurer(ctx?: Ctx): PptxMeasurer {
  let c: Ctx | undefined = ctx;
  const get = (): Ctx => {
    if (!c) {
      const cv = typeof OffscreenCanvas !== 'undefined' ? new OffscreenCanvas(1, 1) : document.createElement('canvas');
      c = cv.getContext('2d') as Ctx;
    }
    return c;
  };
  const words = new Map<string, Map<string, number>>();
  const metricsCache = new Map<string, Float32Array>();
  let entries = 0;

  const table = (css: string) => {
    let t = words.get(css);
    if (!t) words.set(css, (t = new Map()));
    return t;
  };

  const measure = (g: Ctx, t: Map<string, number>, s: string): number => {
    let w = t.get(s);
    if (w === undefined) {
      w = g.measureText(s).width;
      t.set(s, w);
      entries++;
    }
    return w;
  };

  /** 조각 하나의 폭: 고정폭 문자군은 글자별 캐시의 합, 나머지는 한 덩어리로 잰다. */
  const piece = (g: Ctx, t: Map<string, number>, s: string): number => {
    if (s.length === 0) return 0;
    const hit = t.get(s);
    if (hit !== undefined) return hit;
    let total = 0;
    let rest = '';
    for (const ch of s) {
      if (FIXED.test(ch)) {
        if (rest) { total += measure(g, t, rest); rest = ''; }
        total += measure(g, t, ch);
      } else rest += ch;
    }
    if (rest) total += measure(g, t, rest);
    // 조각 전체도 넣어 다음 번에 한 번에 찾는다(위 글자별 항목과 합이 같다)
    if (s.length > 1 && !t.has(s)) { t.set(s, total); entries++; }
    return total;
  };

  return {
    metrics(css) {
      const hit = metricsCache.get(css);
      if (hit) return hit;
      const g = get();
      g.font = css;
      const m = g.measureText('Hg') as TextMetrics;
      const size = pxOf(css);
      // fontBoundingBox*는 글꼴 자체의 줄 높이(Chrome 87+, Safari 11.1+). 없으면 글자 상자로, 그것도 없으면 비율로.
      const asc = m.fontBoundingBoxAscent ?? m.actualBoundingBoxAscent ?? size * 0.93;
      const desc = m.fontBoundingBoxDescent ?? m.actualBoundingBoxDescent ?? size * 0.25;
      const out = new Float32Array([asc > 0 ? asc : size * 0.93, desc > 0 ? desc : size * 0.25]);
      metricsCache.set(css, out);
      return out;
    },
    widths(css, joined) {
      const g = get();
      if (entries > MAX_ENTRIES) this.reset();
      g.font = css;
      // 자간은 Rust가 글자 수만큼 더한다. 캔버스는 0으로 둔다.
      if ('letterSpacing' in g) g.letterSpacing = '0px';
      const t = table(css);
      const parts = joined.split('\u0000');
      const out = new Float32Array(parts.length);
      for (let i = 0; i < parts.length; i++) out[i] = piece(g, t, parts[i]);
      return out;
    },
    reset() {
      words.clear();
      metricsCache.clear();
      entries = 0;
    },
  };
}
