// 찍은 도장 사진에서 붉은 잉크만 남긴다(도장 가져오기). 화면과 무관한 순수 계산이라 node 시험이 바로 읽는다.
// 입력은 RGBA 픽셀(캔버스 getImageData와 같은 모양). 붉은 기운(R이 G·B보다 얼마나 센가)만 보므로
// 종이의 그늘·회색·누런 기가 있어도 배경은 투명해진다. 잉크 색은 도장 빨강으로 통일한다.
export const INK_RGB: readonly [number, number, number] = [0xd0, 0x30, 0x2b];
const LOW = 34; // 이 아래는 잉크가 아님(투명)
const HIGH = 96; // 이 위는 온전한 잉크
const SOLID = 96; // 자르기 경계를 잡는 알파 하한
const MIN_INK = 0.002; // 전체 픽셀 대비 잉크가 이보다 적으면 도장이 없다고 본다

export type InkResult = { rgba: Uint8ClampedArray; w: number; h: number; inkPx: number };

/** 붉은 점만 남기고 알파를 준 뒤 잉크 둘레로 자른다. 붉은 잉크를 못 찾으면 null. */
export function extractRedInk(src: Uint8ClampedArray, w: number, h: number, padRatio = 0.06): InkResult | null {
  const n = w * h;
  const alpha = new Uint8ClampedArray(n);
  let x0 = w, y0 = h, x1 = -1, y1 = -1, ink = 0;
  for (let i = 0; i < n; i++) {
    const r = src[i * 4], g = src[i * 4 + 1], b = src[i * 4 + 2];
    const red = r - Math.max(g, b);
    if (red <= LOW) continue;
    const a = red >= HIGH ? 255 : Math.round(((red - LOW) / (HIGH - LOW)) * 255);
    alpha[i] = a;
    if (a >= SOLID) {
      ink++;
      const x = i % w, y = (i / w) | 0;
      if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y;
    }
  }
  if (ink < n * MIN_INK || x1 < x0) return null;
  const pad = Math.round(Math.max(x1 - x0, y1 - y0) * padRatio);
  x0 = Math.max(0, x0 - pad); y0 = Math.max(0, y0 - pad);
  x1 = Math.min(w - 1, x1 + pad); y1 = Math.min(h - 1, y1 + pad);
  const cw = x1 - x0 + 1, ch = y1 - y0 + 1;
  const out = new Uint8ClampedArray(cw * ch * 4);
  for (let y = 0; y < ch; y++) {
    for (let x = 0; x < cw; x++) {
      const a = alpha[(y + y0) * w + (x + x0)];
      const o = (y * cw + x) * 4;
      out[o] = INK_RGB[0]; out[o + 1] = INK_RGB[1]; out[o + 2] = INK_RGB[2]; out[o + 3] = a;
    }
  }
  return { rgba: out, w: cw, h: ch, inkPx: ink };
}
