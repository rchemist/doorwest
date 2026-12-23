// PPTX 찾기: 엔진(`PptxDeck.find_lines`, crates/dw-pptx/src/spotgeom.rs)이 준 글줄 목록에서 낱말을 찾아
// 슬라이드 좌표 사각형을 만든다. 줄마다 run(낱말·공백 조각)을 이어 붙여 찾는다(run 사이가 벌어져 있으면 띄어쓰기로 본다).
// 대소문자는 가리지 않는다. 사각형은 회전해 있으면 네 꼭짓점을 감싸는 사각형이다(배율 1의 슬라이드 px).

export type Rect = { x: number; y: number; w: number; h: number };
/** `[글, x, 너비, 자간, 밑줄, 올라감, 내려감, 글꼴]`. x·밑줄은 줄 공간(글상자 왼쪽 위가 원점)의 px다. */
export type FindRun = [string, number, number, number, number, number, number, string];
/** 한 줄. `m`은 줄 공간 → 슬라이드 격자 `[a,b,c,d,e,f]`. */
export type FindLine = { m: number[]; r: FindRun[] };
/** 글꼴 `font`로 `text` 한 조각의 너비(px). 자간은 더하지 않는다. */
export type Width = (font: string, text: string) => number;

const sizeOf = (font: string): number => {
  const m = /([\d.]+)px/.exec(font);
  return m ? parseFloat(m[1]) : 16;
};

function prefixWidth(r: FindRun, chars: number, width: Width): number {
  if (chars <= 0) return 0;
  if (chars >= r[0].length) return r[2];
  return width(r[7], r[0].slice(0, chars)) + r[3] * chars;
}

/** 줄 목록에서 `q`를 찾는다. 찾은 곳마다 사각형 하나. */
export function findRects(lines: FindLine[], q: string, width: Width): Rect[] {
  const needle = q.toLowerCase();
  const out: Rect[] = [];
  if (!needle) return out;
  for (const L of lines) {
    let s = '';
    const map: { run: number; ch: number }[] = [];
    L.r.forEach((r, i) => {
      const prev = L.r[i - 1];
      if (prev && !/\s$/.test(prev[0]) && !/^\s/.test(r[0]) && r[1] - (prev[1] + prev[2]) > sizeOf(r[7]) * 0.15) {
        s += ' ';
        map.push({ run: -1, ch: 0 });
      }
      for (let k = 0; k < r[0].length; k++) map.push({ run: i, ch: k });
      s += r[0];
    });
    const hay = s.toLowerCase();
    if (hay.length !== s.length) continue; // 대소문자 변환으로 길이가 바뀌는 드문 글자는 건너뛴다.
    for (let at = hay.indexOf(needle); at >= 0; at = hay.indexOf(needle, at + Math.max(1, needle.length))) {
      let x1 = Infinity, x2 = -Infinity, top = Infinity, bot = -Infinity;
      for (let k = at; k < at + needle.length; k++) {
        const e = map[k];
        if (!e || e.run < 0) continue;
        const r = L.r[e.run];
        x1 = Math.min(x1, r[1] + prefixWidth(r, e.ch, width));
        x2 = Math.max(x2, r[1] + prefixWidth(r, e.ch + 1, width));
        top = Math.min(top, r[4] - r[5]);
        bot = Math.max(bot, r[4] + r[6]);
      }
      if (!isFinite(x1)) continue;
      const [a, b, c, d, e, f] = L.m;
      const pts = [[x1, top], [x2, top], [x1, bot], [x2, bot]].map(([x, y]) => [a * x + c * y + e, b * x + d * y + f]);
      const xs = pts.map((p) => p[0]), ys = pts.map((p) => p[1]);
      const minX = Math.min(...xs), minY = Math.min(...ys);
      out.push({ x: minX, y: minY, w: Math.max(...xs) - minX, h: Math.max(...ys) - minY });
    }
  }
  return out;
}
