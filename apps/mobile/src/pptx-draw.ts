// PPTX 엔진의 그리기 목록(DisplayList, crates/dw-pptx/src/render)을 Canvas 2D로 그린다.
// 입력은 Rust가 만든 JSON(`{"w","h","c":[…]}`, 형식은 crates/dw-pptx/src/render/mod.rs)이고 좌표는 슬라이드 px(96dpi)다.
// `["x",m]`은 지금 격자를 바꾼다. 그리기 쪽은 부르기 전의 격자(화면 배율·해상도)를 그 앞에 곱한다.
// 선 굵기·대시·화살표는 슬라이드 px다. 그래서 선은 격자를 미리 점에 적용해 화면 배율로만 긋는다.

/** 글자 `["T",글,x,y,글꼴,색,a,자간,커닝,rtl,외곽선,장식]`: 글꼴은 잴 때 쓴 CSS font 문자열이고 (x,y)는 왼쪽 끝 밑줄(baseline)이다. 장식 = `[[x0,x1,y,굵기,무늬],…]`(무늬 0 실선·1 점선·2 파선·3 물결). */
/** 채움: `["#",색,a]` `["l",[x0,y0,x1,y1],끝]` `["r"|"g",[fx,fy,r0,cx,cy,rx,ry],끝]` `["i",그림,상자,자르기,a]` `["t",그림,원점,크기,뒤집기,a]`. 끝은 `[위치,색,a,…]`. */
export type Paint = unknown[];
type Seg = number[];
type M = [number, number, number, number, number, number];
type Xy = [number, number];
type Style = string | CanvasGradient;

export interface DisplayList {
  w: number;
  h: number;
  c: unknown[][];
}

/** 차트 자리(`["C",번호,id,[x,y,w,h]]`). 번호는 슬라이드의 차트 배치 목록(`PptxCharts`)에서의 순서, id는 도형 번호다. */
export interface ChartSlot {
  index: number;
  id: number;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface DrawOptions {
  /** 부르기 전의 캔버스 격자(생략하면 지금 격자). */
  base?: DOMMatrix;
  /** 목록이 이름하는 그림 조각(`ppt/media/…`). 없으면 그 그림을 건너뛴다. */
  image?: (media: string) => CanvasImageSource | null | undefined;
  /**
   * 차트 자리를 만날 때마다 부른다(차트 wasm으로 그리는 쪽이 채운다). 부를 때 `ctx`의 격자는 부르기 전의 격자 × 차트 틀의 격자다:
   * 틀의 왼쪽 위가 원점이고 단위는 슬라이드 px이며, 틀 사각형으로 이미 잘려 있다. 끝나면 상태는 되돌려진다.
   * 없으면 차트는 그리지 않고 `onSkip('chart')`로 알린다.
   */
  drawChart?: (slot: ChartSlot, ctx: CanvasRenderingContext2D) => void;
  /** 그리지 못한 효과(`["k",이유]`)와 없는 그림(`image:…`)을 만날 때마다 부른다. */
  onSkip?: (reason: string) => void;
}

const ID: M = [1, 0, 0, 1, 0, 0];
/** `a` 뒤에 `b`: 점은 먼저 `b`, 그 다음 `a`를 지난다. */
function mul(a: M, b: M): M {
  return [
    a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1],
    a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3],
    a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5],
  ];
}
/** 격자의 눈금: 단위 길이가 늘어나는 배율. */
const scaleOf = (m: M): number => Math.sqrt(Math.abs(m[0] * m[3] - m[1] * m[2]));

/** 대시 무늬(굵기 배수): 끊긴 조각과 빈 조각. */
const DASH: Record<string, number[]> = {
  dot: [1, 1], sysDot: [1, 1], dash: [4, 3], lgDash: [8, 3], sysDash: [3, 1],
  dashDot: [4, 3, 1, 3], dashDotDot: [4, 3, 1, 3, 1, 3], lgDashDot: [8, 3, 1, 3], sysDashDot: [3, 1, 1, 1],
  lgDashDotDot: [8, 3, 1, 3, 1, 3], sysDashDotDot: [3, 1, 1, 1, 1, 1],
};
const CAP: Record<string, CanvasLineCap> = { b: 'butt', r: 'round', s: 'square' };
const JOIN: Record<string, CanvasLineJoin> = { m: 'miter', r: 'round', b: 'bevel' };
/** 화살표 크기(sm·med·lg)는 굵기의 배수: 넓이 2·3·5, 길이도 2·3·5. */
const SIZE: Record<string, number> = { sm: 2, med: 3, lg: 5 };
/** 사각 경로 그라데이션을 채우는 띠 수. 캔버스 깡통 그라데이션은 타원만 그린다. */
const BANDS = 48;

/** 경로(`M x y`·`L x y`·`C …`·`Z`)를 조각별 세그먼트로 나눠 격자 `m`로 옮긴다. 조각의 첫 세그먼트는 `0 x y`. */
function read(d: string, m: M): Seg[][] {
  const subs: Seg[][] = [];
  let s: Seg[] | null = null;
  const t = d.match(/[MLCZ]|-?[\d.]+/g) ?? [];
  const pt = (i: number): number[] => {
    const x = +t[i];
    const y = +t[i + 1];
    return [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
  };
  for (let i = 0; i < t.length; i++) {
    const k = t[i];
    if (k === 'Z') {
      s?.push([3]);
      continue;
    }
    const n = k === 'C' ? 3 : 1;
    if (k === 'M') subs.push((s = []));
    const g: Seg = [k === 'M' ? 0 : k === 'L' ? 1 : 2];
    for (let j = 0; j < n; j++) g.push(...pt(i + 1 + j * 2));
    s?.push(g);
    i += n * 2;
  }
  return subs;
}

function path(subs: Seg[][]): Path2D {
  const p = new Path2D();
  for (const s of subs) {
    for (const g of s) {
      if (g[0] === 3) p.closePath();
      else if (g[0] === 0) p.moveTo(g[1], g[2]);
      else if (g[0] === 1) p.lineTo(g[1], g[2]);
      else p.bezierCurveTo(g[1], g[2], g[3], g[4], g[5], g[6]);
    }
  }
  return p;
}

const segEnd = (g: Seg): Xy => [g[g.length - 2], g[g.length - 1]];

/** 열린 조각 한 끝의 방향: 시작이면 나가는 쪽, 끝이면 들어오는 쪽. */
function tangent(s: Seg[], start: boolean): Xy {
  const g = start ? s[1] : s[s.length - 1];
  const from: Xy = start ? [s[0][1], s[0][2]] : g[0] === 2 ? [g[3], g[4]] : segEnd(s[s.length - 2] ?? g);
  const to: Xy = start ? (g[0] === 2 ? [g[1], g[2]] : segEnd(g)) : segEnd(g);
  const d = Math.hypot(to[0] - from[0], to[1] - from[1]) || 1;
  return [(to[0] - from[0]) / d, (to[1] - from[1]) / d];
}

/** 열린 조각의 한 끝에서 `l`만큼 자른다. 화살표가 선을 덮을 자리다. 곡선은 16조각으로 재 자른다. */
function trim(s: Seg[], l: number, start: boolean): void {
  for (;;) {
    const g = start ? s[1] : s[s.length - 1];
    if (!g || g[0] === 0 || g[0] === 3) return;
    const before = start ? s[0] : s[s.indexOf(g) - 1];
    const [ax, ay] = segEnd(before);
    if (g[0] === 1) {
      const dist = Math.hypot(g[1] - ax, g[2] - ay);
      if (dist <= l) {
        s.splice(s.indexOf(g), 1);
        l -= dist;
        continue;
      }
      const k = l / dist;
      const dx = (g[1] - ax) * k;
      const dy = (g[2] - ay) * k;
      if (start) {
        before[before.length - 2] += dx;
        before[before.length - 1] += dy;
      } else {
        g[1] -= dx;
        g[2] -= dy;
      }
      return;
    }
    // 3차 곡선: 끝에서 `l` 들어간 매개변수 t를 찾아 남는 쪽만 둔다.
    const x = [ax, g[1], g[3], g[5]];
    const y = [ay, g[2], g[4], g[6]];
    const bez = (t: number): Xy => {
      const u = 1 - t;
      const k = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t];
      return [k[0] * x[0] + k[1] * x[1] + k[2] * x[2] + k[3] * x[3], k[0] * y[0] + k[1] * y[1] + k[2] * y[2] + k[3] * y[3]];
    };
    const step: number[] = [];
    let run = 0;
    let q = bez(0);
    for (let i = 0; i < 16; i++) {
      const r = bez((i + 1) / 16);
      step.push(Math.hypot(r[0] - q[0], r[1] - q[1]));
      q = r;
    }
    if (step.reduce((a, b) => a + b, 0) <= l) {
      s.splice(s.indexOf(g), 1);
      continue;
    }
    let t = 1;
    for (let i = 0; i < 16; i++) {
      const k = start ? i : 15 - i;
      if (run + step[k] >= l) {
        t = (k + (start ? 1 - (run + step[k] - l) / step[k] : (run + step[k] - l) / step[k])) / 16;
        break;
      }
      run += step[k];
    }
    const mid = (j: number): number => x[j] + (x[j + 1] - x[j]) * t;
    const midy = (j: number): number => y[j] + (y[j + 1] - y[j]) * t;
    const bx = mid(1) + (mid(2) - mid(1)) * t;
    const by = midy(1) + (midy(2) - midy(1)) * t;
    const cx = mid(0) + (mid(1) - mid(0)) * t;
    const cy = midy(0) + (midy(1) - midy(0)) * t;
    if (start) {
      g[1] = mid(2);
      g[2] = midy(2);
      g[3] = bx;
      g[4] = by;
      s[0][1] = cx + (bx - cx) * t;
      s[0][2] = cy + (by - cy) * t;
    } else {
      g[1] = mid(0);
      g[2] = midy(0);
      g[3] = cx;
      g[4] = cy;
      g[5] = cx + (bx - cx) * t;
      g[6] = cy + (by - cy) * t;
    }
    return;
  }
}

/** 선 끝(화살표) 하나: `tip`에서 선 쪽으로 길이 `l`, `dir`은 끝에서 바깥을 가리킨다. `w`·`l`은 굵기의 배수다. */
function lineEnd(ctx: CanvasRenderingContext2D, e: string[], tip: Xy, dir: Xy): void {
  const [kind, w, l] = [e[0], (SIZE[e[1]] ?? 3) * ctx.lineWidth, (SIZE[e[2]] ?? 3) * ctx.lineWidth];
  if (kind === 'none' || w <= 0 || l <= 0) return;
  const at = (a: number, b: number): Xy => [tip[0] - dir[0] * l * a - dir[1] * w * b / 2, tip[1] - dir[1] * l * a + dir[0] * w * b / 2];
  if (kind === 'oval') {
    const c = at(0.5, 0);
    ctx.beginPath();
    ctx.ellipse(c[0], c[1], l / 2, w / 2, Math.atan2(dir[1], dir[0]), 0, Math.PI * 2);
    ctx.fill();
    return;
  }
  if (kind === 'arrow') {
    const cap = ctx.lineCap;
    ctx.lineCap = 'butt';
    for (const b of [1, -1]) {
      const barb = new Path2D();
      barb.moveTo(tip[0], tip[1]);
      barb.lineTo(...at(1, b));
      ctx.stroke(barb);
    }
    ctx.lineCap = cap;
    return;
  }
  const n = { triangle: [[1, 1], [1, -1]], stealth: [[1, 1], [0.6, 0], [1, -1]], diamond: [[0.5, 1], [1, 0], [0.5, -1]] }[kind];
  if (!n) return;
  const p = new Path2D();
  p.moveTo(tip[0], tip[1]);
  for (const [a, b] of n) p.lineTo(...at(a, b));
  p.closePath();
  ctx.fill(p);
}

/** `#rrggbb`과 투명도 → `rgba()`. */
function rgba(hex: string, a: number): string {
  return `rgba(${parseInt(hex.slice(1, 3), 16)},${parseInt(hex.slice(3, 5), 16)},${parseInt(hex.slice(5, 7), 16)},${a})`;
}
type Rgb = [number, number, number, number];
const chan = (hex: string, a: number): Rgb => [parseInt(hex.slice(1, 3), 16), parseInt(hex.slice(3, 5), 16), parseInt(hex.slice(5, 7), 16), a];
const css = (c: Rgb): string => `rgba(${c[0]},${c[1]},${c[2]},${c[3]})`;

/** 끝 목록 `[위치,색,a,…]`에서 `t`(0..1)의 색. 끝 사이는 직선으로 섞는다. */
function stopAt(list: unknown[], t: number): string {
  const n = list.length / 3;
  if (n === 0) return 'rgba(0,0,0,0)';
  const at = (i: number): Rgb => chan(list[i * 3 + 1] as string, list[i * 3 + 2] as number);
  let i = 0;
  while (i < n - 2 && (list[(i + 1) * 3] as number) < t) i++;
  const p0 = list[i * 3] as number;
  const p1 = list[(i + 1) * 3] as number;
  const k = p1 > p0 ? Math.min(1, Math.max(0, (t - p0) / (p1 - p0))) : 1;
  const a = at(i);
  const b = at(Math.min(n - 1, i + 1));
  return css([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k, a[3] + (b[3] - a[3]) * k]);
}


type Ctx = CanvasRenderingContext2D;

/** 그림 조각을 베껴 둔 캔버스와 그 배율. 같은 조각·크기·배율이면 다시 만들지 않는다. */
type Sheet = { canvas: HTMLCanvasElement | OffscreenCanvas; r: number };
const sheets = new WeakMap<object, Map<string, Sheet>>();
/** 그림 크기(원래 px)가 넘으면 배율을 1로 낮춘다. */
const SHEET_MAX = 4096;

function sheet(img: CanvasImageSource, key: string, w: number, h: number, r: number, draw: (g: Ctx, r: number) => void): Sheet {
  const all = sheets.get(img as object) ?? new Map<string, Sheet>();
  sheets.set(img as object, all);
  let s = all.get(key);
  if (!s) {
    const q = w * r <= SHEET_MAX && h * r <= SHEET_MAX ? r : 1;
    const cw = Math.max(1, Math.ceil(w * q));
    const ch = Math.max(1, Math.ceil(h * q));
    const canvas = typeof OffscreenCanvas === 'undefined' ? Object.assign(document.createElement('canvas'), { width: cw, height: ch }) : new OffscreenCanvas(cw, ch);
    draw(canvas.getContext('2d') as Ctx, q);
    if (all.size > 64) all.clear();
    all.set(key, (s = { canvas, r: q }));
  }
  return s;
}

/** 그림 조각의 원래 크기(px). */
function sizeOf(img: CanvasImageSource): Xy {
  const a = img as HTMLImageElement & HTMLCanvasElement & ImageBitmap & VideoFrame;
  return [a.naturalWidth || a.width || a.codedWidth || 1, a.naturalHeight || a.height || a.codedHeight || 1];
}

/**
 * `list`를 `ctx`에 그린다. 끝나면 격자와 나머지 상태는 부르기 전으로 돌린다.
 * 그리지 못한 것은 그리지 않고 `o.onSkip`으로 알린다.
 */
export function drawPptx(ctx: Ctx, list: DisplayList, o: DrawOptions = {}): void {
  const t = o.base ?? ctx.getTransform();
  const base: M = [t.a, t.b, t.c, t.d, t.e, t.f];
  const stack: M[] = [];
  let m = ID;
  const set = (q: M): void => { ctx.setTransform(q[0], q[1], q[2], q[3], q[4], q[5]); };
  /** 도형 공간의 점을 슬라이드 px로. */
  const local = (x: number, y: number): Xy => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
  const picture = (media: string): CanvasImageSource | null => {
    const img = o.image?.(media);
    if (!img) o.onSkip?.(`image:${media}`);
    return img ?? null;
  };
  const colours = (g: CanvasGradient, list: unknown[]): void => {
    for (let i = 0; i < list.length; i += 3) g.addColorStop(list[i] as number, rgba(list[i + 1] as string, list[i + 2] as number));
  };
  const last = (list: unknown[]): string => rgba(list[list.length - 2] as string, list[list.length - 1] as number);

  /** 단색·선형·원형: 슬라이드 px 공간의 색. */
  const linePaint = (p: Paint): Style | null => {
    const v = p[1] as number[];
    if (p[0] === '#') return rgba(p[1] as string, p[2] as number);
    if (p[0] === 'l') {
      const a = local(v[0], v[1]);
      const b = local(v[2], v[3]);
      const g = ctx.createLinearGradient(a[0], a[1], b[0], b[1]);
      colours(g, p[2] as unknown[]);
      return g;
    }
    if (p[0] === 'r' || p[0] === 'g') {
      // 눈금만큼 늘린 타원. 사각 경로는 끝 타원으로 그린다.
      const s = scaleOf(m);
      const a = local(v[0], v[1]);
      const b = local(v[3], v[4]);
      const g = ctx.createRadialGradient(a[0], a[1], v[2] * s, b[0], b[1], Math.max(v[5], v[6]) * s);
      colours(g, p[2] as unknown[]);
      return g;
    }
    return null;
  };

  /** 그림 조각 하나를 `w × h`로 늘려 반복 무늬로. 원점은 `at`, 공간은 지금의 것이다. */
  const pattern = (img: CanvasImageSource, key: string, w: number, h: number, at: Xy, draw: (g: Ctx, r: number) => void): CanvasPattern | null => {
    const r = Math.min(4, Math.max(1, Math.ceil(scaleOf(mul(base, m)) * 4) / 4));
    const s = sheet(img, key, w, h, r, draw);
    const p = ctx.createPattern(s.canvas, 'repeat');
    p?.setTransform(new DOMMatrix([1 / s.r, 0, 0, 1 / s.r, at[0], at[1]]));
    return p;
  };

  /**
   * 채움 칠하기. 단색·선형·원형은 색을 돌려주고, 타원·사각·그림은 지금 격자에서 `on`을 직접 채운다(돌려주는 것은 없음).
   * `clip`이면 칠 대신 `on`으로 자른다(선에 쓴다).
   */
  const fill = (p: Paint, on: Path2D): void => {
    const v = p[1] as number[];
    switch (p[0]) {
      case '#': ctx.fillStyle = rgba(p[1] as string, p[2] as number); ctx.fill(on, 'nonzero'); break;
      case 'l': {
        const g = ctx.createLinearGradient(v[0], v[1], v[2], v[3]);
        colours(g, p[2] as unknown[]);
        ctx.fillStyle = g;
        ctx.fill(on, 'nonzero');
        break;
      }
      case 'r': {
        const list = p[2] as unknown[];
        if (!(v[5] > 0) || !(v[6] > 0)) {
          ctx.fillStyle = last(list);
          ctx.fill(on, 'nonzero');
        } else if (Math.abs(v[6] - v[5]) < 0.001 * v[5]) {
          const g = ctx.createRadialGradient(v[0], v[1], v[2], v[3], v[4], v[5]);
          colours(g, list);
          ctx.fillStyle = g;
          ctx.fill(on, 'nonzero');
        } else {
          // 타원: 세로로 늘어난 공간에서는 원이다. 자른 뒤 공간을 바꿔 큰 사각을 칠한다.
          ctx.save();
          ctx.clip(on);
          ctx.translate(v[3], v[4]);
          ctx.scale(1, v[6] / v[5]);
          const g = ctx.createRadialGradient(v[0] - v[3], (v[1] - v[4]) * v[5] / v[6], v[2], 0, 0, v[5]);
          colours(g, list);
          ctx.fillStyle = g;
          ctx.fillRect(-1e5, -1e5, 2e5, 2e5);
          ctx.restore();
        }
        break;
      }
      case 'g': {
        // 사각 경로: 초점을 지나 끝 타원의 상자로 줄어드는 사각들. 바깥부터 덮어 쓴다.
        ctx.save();
        ctx.clip(on);
        const list = p[2] as unknown[];
        const t0 = v[2] > 0 ? Math.min(0.99, v[2] / Math.max(v[5], v[6])) : 0;
        for (let i = BANDS; i >= 0; i--) {
          const t = t0 + (1 - t0) * (i / BANDS);
          const l = v[0] + (v[3] - v[5] - v[0]) * t;
          const r = v[0] + (v[3] + v[5] - v[0]) * t;
          const u = v[1] + (v[4] - v[6] - v[1]) * t;
          const d = v[1] + (v[4] + v[6] - v[1]) * t;
          const b = new Path2D();
          b.moveTo(l, u);
          b.lineTo(r, u);
          b.lineTo(r, d);
          b.lineTo(l, d);
          b.closePath();
          ctx.fillStyle = stopAt(list, t);
          ctx.fill(b);
        }
        ctx.restore();
        break;
      }
      case 'i': {
        const d = p[2] as number[];
        const img = picture(String(p[1]));
        if (!img || d[2] <= 0 || d[3] <= 0) break;
        const [iw, ih] = sizeOf(img);
        const q = (g: Ctx, r: number): void => {
          const c = p[3] as number[] | null;
          g.setTransform(r, 0, 0, r, 0, 0);
          g.drawImage(img, (c?.[0] ?? 0) * iw, (c?.[1] ?? 0) * ih, iw * (1 - (c?.[0] ?? 0) - (c?.[2] ?? 0)), ih * (1 - (c?.[1] ?? 0) - (c?.[3] ?? 0)), 0, 0, d[2], d[3]);
        };
        const q2 = pattern(img, `i|${d.join(',')}|${(p[3] as number[] | null)?.join(',')}`, d[2], d[3], [d[0], d[1]], q);
        if (!q2) break;
        ctx.save();
        ctx.globalAlpha *= p[4] as number;
        ctx.fillStyle = q2;
        ctx.fill(on, 'nonzero');
        ctx.restore();
        break;
      }
      case 't': {
        const at = p[2] as Xy;
        const flip = String(p[4]);
        const img = picture(String(p[1]));
        if (!img) break;
        const [iw, ih] = sizeOf(img);
        // p[3] = 그림 원래 크기에 곱할 배율(96dpi로 본다)
        const size: Xy = [iw * (p[3] as Xy)[0], ih * (p[3] as Xy)[1]];
        if (!(size[0] > 0 && size[1] > 0)) break;
        const q = (g: Ctx, r: number): void => {
          for (const [x, y] of [[0, 0], ...(flip.includes('x') ? [[1, 0]] : []), ...(flip.includes('y') ? [[0, 1]] : []), ...(flip === 'xy' ? [[1, 1]] : [])]) {
            g.setTransform(r * (x ? -1 : 1) * size[0] / iw, 0, 0, r * (y ? -1 : 1) * size[1] / ih, r * x * size[0] * 2, r * y * size[1] * 2);
            g.drawImage(img, 0, 0);
          }
        };
        const q2 = pattern(img, `t|${size.join(',')}|${flip}`, size[0] * (flip.includes('x') ? 2 : 1), size[1] * (flip.includes('y') ? 2 : 1), at, q);
        if (!q2) break;
        ctx.save();
        ctx.globalAlpha *= p[5] as number;
        ctx.fillStyle = q2;
        ctx.fill(on, 'nonzero');
        ctx.restore();
        break;
      }
      default: o.onSkip?.(`paint:${String(p[0])}`);
    }
  };

  /** 선 긋기(슬라이드 px 공간). 굵기·대시·끝 모양은 그대로, 점만 도형 격자로 옮긴다. */
  const line = (d: string, s: unknown[]): void => {
    const paint = s[1] as Paint;
    if (paint[0] === 'i' || paint[0] === 't') o.onSkip?.('line-image');
    const style = linePaint(paint);
    if (!style) return;
    const width = s[0] as number;
    const dash = s[2];
    ctx.lineWidth = width;
    ctx.lineCap = CAP[s[3] as string] ?? 'butt';
    ctx.lineJoin = JOIN[s[4] as string] ?? 'miter';
    ctx.setLineDash(dash == null ? [] : (typeof dash === 'string' ? DASH[dash] ?? [] : (dash as number[])).map((v) => v * width));
    ctx.strokeStyle = style;
    ctx.fillStyle = style;
    const subs = read(d, m);
    // 화살표는 닫히지 않은 조각의 끝에만 붙는다.
    const open = subs.filter((q) => q.length > 1 && q[q.length - 1][0] !== 3);
    for (const [e, begin] of [[s[5], true], [s[6], false]] as [string[] | null, boolean][]) {
      const q = begin ? open[0] : open[open.length - 1];
      if (!e || !q) continue;
      const tip: Xy = begin ? [q[0][1], q[0][2]] : segEnd(q[q.length - 1]);
      const d = tangent(q, begin);
      if (e[0] !== 'none' && e[0] !== 'arrow') trim(q, (SIZE[e[2]] ?? 3) * width, begin);
      lineEnd(ctx, e, tip, begin ? [-d[0], -d[1]] : d);
    }
    ctx.stroke(path(subs));
  };

  /** 글자 한 줄 조각과 밑줄·취소선. 글꼴·자간 같은 상태는 끝나면 돌려 놓는다. */
  const text = (c: unknown[]): void => {
    const [, t, x, y, font, color, a, ls, kern, rtl, outline, decor] = c as [string, string, number, number, string, string, number, number, number, number, number | null, number[][]];
    set(mul(base, m));
    ctx.save();
    const g = ctx as Ctx & { letterSpacing?: string; fontKerning?: CanvasFontKerning };
    ctx.font = font;
    ctx.textAlign = 'left';
    ctx.textBaseline = 'alphabetic';
    ctx.direction = rtl ? 'rtl' : 'ltr';
    if ('letterSpacing' in g) g.letterSpacing = `${ls}px`;
    if ('fontKerning' in g) g.fontKerning = kern ? 'normal' : 'none';
    const fillStyle = rgba(color, a);
    ctx.fillStyle = fillStyle;
    if (outline != null) {
      ctx.strokeStyle = fillStyle;
      ctx.lineWidth = outline;
      ctx.lineJoin = 'round';
      ctx.strokeText(t, x, y);
    }
    ctx.fillText(t, x, y);
    for (const [x0, x1, dy, w, dash] of decor) {
      ctx.strokeStyle = fillStyle;
      ctx.lineWidth = w;
      ctx.setLineDash(dash === 1 ? [w, w] : dash === 2 ? [w * 3, w * 2] : []);
      const p = new Path2D();
      if (dash === 3) {
        // 물결: 마루와 골을 번갈아 잇는다.
        const step = Math.max(2, w * 2);
        p.moveTo(x0, dy);
        for (let px = x0, up = true; px < x1; px += step, up = !up) p.lineTo(Math.min(x1, px + step), dy + (up ? -w : w));
      } else {
        p.moveTo(x0, dy);
        p.lineTo(x1, dy);
      }
      ctx.stroke(p);
    }
    ctx.restore();
  };

  for (const c of list.c) {
    switch (c[0]) {
      case 'x': m = c[1] as M; break;
      case 'S': stack.push(m); ctx.save(); break;
      case 'R': m = stack.pop() ?? ID; ctx.restore(); break;
      case 'k': o.onSkip?.(String(c[1])); break;
      case 'T': text(c); break;
      case 'C': {
        if (!o.drawChart) {
          o.onSkip?.('chart');
          break;
        }
        const d = c[3] as number[];
        set(mul(base, m));
        ctx.save();
        const q = new Path2D();
        q.rect(d[0], d[1], d[2], d[3]);
        ctx.clip(q);
        try {
          o.drawChart({ index: c[1] as number, id: c[2] as number, x: d[0], y: d[1], w: d[2], h: d[3] }, ctx);
        } finally {
          ctx.restore();
        }
        break;
      }
      case 'c': set(mul(base, m)); ctx.clip(new Path2D(String(c[1])), 'nonzero'); break;
      case 'f': {
        set(mul(base, m));
        fill(c[2] as Paint, new Path2D(String(c[1])));
        break;
      }
      case 'i': {
        const img = picture(String(c[1]));
        if (!img) break;
        const d = c[2] as number[];
        const s = c[3] as number[] | null;
        const [iw, ih] = sizeOf(img);
        set(mul(base, m));
        ctx.save();
        ctx.globalAlpha *= c[4] as number;
        ctx.drawImage(img, (s?.[0] ?? 0) * iw, (s?.[1] ?? 0) * ih, iw * (1 - (s?.[0] ?? 0) - (s?.[2] ?? 0)), ih * (1 - (s?.[1] ?? 0) - (s?.[3] ?? 0)), d[0], d[1], d[2], d[3]);
        ctx.restore();
        break;
      }
      case 'r': {
        const d = c[1] as number[];
        set(mul(base, m));
        if (c[2]) {
          const q = new Path2D();
          q.rect(d[0], d[1], d[2], d[3]);
          fill(c[2] as Paint, q);
        }
        if (c[3]) {
          set(base);
          ctx.save();
          line(`M${d[0]} ${d[1]} L${d[0] + d[2]} ${d[1]} L${d[0] + d[2]} ${d[1] + d[3]} L${d[0]} ${d[1] + d[3]} Z`, c[3] as unknown[]);
          ctx.restore();
        }
        break;
      }
      case 's': {
        set(base);
        ctx.save();
        line(String(c[1]), c[2] as unknown[]);
        ctx.restore();
        break;
      }
      default: break;
    }
  }
  set(base);
}
