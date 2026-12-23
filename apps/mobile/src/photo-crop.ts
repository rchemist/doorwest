// 사진 자르기 계산. 화면·엔진과 무관한 순수 함수라 node 시험이 바로 읽는다.
// 좌표는 모두 원본 사진 픽셀. 칸 비율 ratio = 폭 ÷ 높이.

export const PHOTO_RATIO = 3 / 4; // 증명사진 기본 비율
export const PHOTO_MAX_SIDE = 1200; // 문서에 넣는 사진의 긴 변 상한(px)
export const PHOTO_JPEG_QUALITY = 0.85;
export const PHOTO_MAX_ZOOM = 4;

export type Rect = { x: number; y: number; w: number; h: number };

/** 칸 비율이 이상하면(0·NaN·너무 길쭉) 기본 3:4로, 허용은 1:3~3:1. */
export function sanitizeRatio(r: number | null | undefined): number {
  return typeof r === 'number' && Number.isFinite(r) && r >= 1 / 3 && r <= 3 ? r : PHOTO_RATIO;
}

/** 확대 1배일 때 자르는 틀: 원본 안에 들어가는 가장 큰 ratio 비율 사각형의 크기. */
export function baseSize(srcW: number, srcH: number, ratio: number): { w: number; h: number } {
  const r = sanitizeRatio(ratio);
  return srcW / srcH > r ? { w: srcH * r, h: srcH } : { w: srcW, h: srcW / r };
}

export const clampZoom = (z: number) => (Number.isFinite(z) ? Math.min(PHOTO_MAX_ZOOM, Math.max(1, z)) : 1);

/**
 * 잘라낼 사각형. (cx, cy)는 틀 가운데(원본 좌표), zoom은 1~4배. 틀이 원본 밖으로 나가지 않게 가운데를 당겨 온다.
 * 정수 픽셀로 돌려주며, 폭·높이는 최소 1이다.
 */
export function cropRect(srcW: number, srcH: number, ratio: number, zoom: number, cx: number, cy: number): Rect {
  const b = baseSize(srcW, srcH, ratio);
  const z = clampZoom(zoom);
  const w = Math.max(1, Math.min(srcW, Math.round(b.w / z)));
  const h = Math.max(1, Math.min(srcH, Math.round(b.h / z)));
  const x = Math.round(Math.min(Math.max(cx - w / 2, 0), srcW - w));
  const y = Math.round(Math.min(Math.max(cy - h / 2, 0), srcH - h));
  return { x, y, w, h };
}

/** 끌기: 화면에서 (dx, dy)px 끌면 사진이 그만큼 따라오므로 틀 가운데는 반대로 움직인다. srcPerView = 화면 1px이 원본 몇 px인지. */
export function panCenter(cx: number, cy: number, dx: number, dy: number, srcPerView: number): { cx: number; cy: number } {
  return { cx: cx - dx * srcPerView, cy: cy - dy * srcPerView };
}

/** 문서에 넣을 크기: 긴 변이 max를 넘으면 비율을 지켜 줄이고, 작으면 그대로(키우지 않는다). */
export function outputSize(w: number, h: number, max = PHOTO_MAX_SIDE): { w: number; h: number } {
  const k = Math.min(1, max / Math.max(w, h));
  return { w: Math.max(1, Math.round(w * k)), h: Math.max(1, Math.round(h * k)) };
}

/** 칸 안쪽(inner)에 사진 비율(ratio)을 지켜 꽉 들어가는 크기(contain). 단위는 입력과 같다. */
export function fitInside(innerW: number, innerH: number, ratio: number): { w: number; h: number } {
  const r = sanitizeRatio(ratio);
  return innerW / innerH > r ? { w: innerH * r, h: innerH } : { w: innerW, h: innerW / r };
}
