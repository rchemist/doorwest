// 이름 도장 그림 만들기: 앱에 묶은 OFL 글꼴로 캔버스에 그려 빨간 투명 PNG로 돌려준다.
// 글꼴은 앱 안에 있고 내려받지 않는다. 부분 집합에 없는 글자는 NotoSansKR-Form 으로 대신 그린다.
import { isLatinName, latinLines, layoutStamp, boxSide, stampName, STAMP_RED, STAMP_WIDTH_MM, type StampShape } from './stamp-layout';
import myeongjoUrl from './fonts/Stamp-Myeongjo.woff2?url';
import brushUrl from './fonts/Stamp-Brush.woff2?url';
import songUrl from './fonts/Stamp-SongMyung.woff2?url';
import fallbackUrl from './fonts/NotoSansKR-Form.woff?url';
import { t } from './i18n.ts';

export type StampFont = 'myeongjo' | 'brush' | 'song';
export const STAMP_FONTS: { id: StampFont; label: string; family: string; url: string; weight: string }[] = [
  { id: 'myeongjo', label: t("명조"), family: 'DW Stamp Myeongjo', url: myeongjoUrl, weight: '700' },
  { id: 'brush', label: t("붓글씨"), family: 'DW Stamp Brush', url: brushUrl, weight: '400' },
  { id: 'song', label: t("손글씨"), family: 'DW Stamp Song', url: songUrl, weight: '400' },
];
const FALLBACK_FAMILY = 'DW Stamp Fallback';
const SIZE = 480; // 그림 한 변(px)
export { STAMP_WIDTH_MM }; // 문서에 놓을 폭(mm). 서명(30mm)보다 훨씬 작은 실제 도장 크기.

let loading: Promise<void> | null = null;
function loadFonts(): Promise<void> {
  loading ??= (async () => {
    const faces = [
      ...STAMP_FONTS.map((f) => new FontFace(f.family, `url(${f.url})`, { weight: f.weight })),
      new FontFace(FALLBACK_FAMILY, `url(${fallbackUrl})`),
    ];
    await Promise.all(faces.map(async (f) => { await f.load(); document.fonts.add(f); }));
  })().catch((e) => { loading = null; throw e; });
  return loading;
}

export type StampPng = { url: string; bytes: Uint8Array; wPx: number; hPx: number };

/** 이름 도장 PNG. 이름이 비면 null. 글꼴을 못 불러와도 대체 글꼴로 그린다. */
export async function renderStamp(rawName: string, shape: StampShape, font: StampFont): Promise<StampPng | null> {
  const name = stampName(rawName);
  if (!name) return null;
  try { await loadFonts(); } catch { /* 대체 글꼴로 계속한다 */ }
  const spec = STAMP_FONTS.find((f) => f.id === font) ?? STAMP_FONTS[0];
  const c = document.createElement('canvas');
  c.width = c.height = SIZE;
  const ctx = c.getContext('2d')!;
  ctx.fillStyle = STAMP_RED;
  ctx.strokeStyle = STAMP_RED;
  ctx.lineJoin = 'round';
  const lw = SIZE * 0.045;
  ctx.lineWidth = lw;
  const pad = lw / 2 + SIZE * 0.01;
  if (shape === 'round') {
    ctx.beginPath();
    ctx.arc(SIZE / 2, SIZE / 2, SIZE / 2 - pad, 0, Math.PI * 2);
    ctx.stroke();
  } else {
    const r = SIZE * 0.05;
    ctx.beginPath();
    ctx.roundRect(pad, pad, SIZE - pad * 2, SIZE - pad * 2, r);
    ctx.stroke();
  }
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  if (isLatinName(name)) {
    // 영문 이름: 가로 한두 줄, 상자 안에 들어가게 글자 크기를 맞춘다. 영문 글자는 시스템 세리프로 그린다.
    const lines = latinLines(name);
    const boxW = boxSide(shape) * SIZE * (lines.length === 1 ? 1.05 : 0.95);
    let px = Math.round(SIZE * (lines.length === 1 ? 0.2 : 0.17));
    const fontAt = (n: number) => `700 ${n}px Georgia, "Times New Roman", "${FALLBACK_FAMILY}", serif`;
    for (; px > 12; px -= 2) {
      ctx.font = fontAt(px);
      if (Math.max(...lines.map((l) => ctx.measureText(l).width)) <= boxW) break;
    }
    ctx.font = fontAt(px);
    const lh = px * 1.15;
    lines.forEach((l, i) => ctx.fillText(l, SIZE / 2, SIZE / 2 + (i - (lines.length - 1) / 2) * lh));
  } else for (const cell of layoutStamp(name, shape)) {
    const px = Math.round(cell.size * SIZE);
    ctx.font = `${spec.weight} ${px}px "${spec.family}", "${FALLBACK_FAMILY}", sans-serif`;
    // 한글은 글꼴 전체 높이의 중앙이 눈에 보이는 중앙보다 약간 아래라 살짝 올린다.
    ctx.fillText(cell.ch, cell.cx * SIZE, cell.cy * SIZE - px * 0.04);
  }
  const url = c.toDataURL('image/png');
  const bin = atob(url.slice(url.indexOf(',') + 1));
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return { url, bytes, wPx: SIZE, hPx: SIZE };
}
