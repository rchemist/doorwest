// 서명 고르기: 저장해 둔 것, 마우스·트랙패드로 그리기, 그림 파일, 이름 도장.
// 저장 목록·도장 만들기·붉은 도장 따기는 폰 앱과 같은 모듈이다.
import { dataUrlToBytes, forgetSignUrl, readList, saveSignUrl, STAMP_HEAD } from '../../../mobile/src/sign-store';
import type { SignImage } from '../../../mobile/src/sign';
import { renderStamp, STAMP_WIDTH_MM } from '../../../mobile/src/stamp';
import { extractRedInk } from '../../../mobile/src/stamp-photo';
import { stampName, stampUnsupported, type StampShape } from '../../../mobile/src/stamp-layout';
import { notice } from '../dialog';
import { t, tx } from '../i18n';
import { button, sheet } from './pdf-myinfo';

const INK = '#111113';
type Tab = 'saved' | 'draw' | 'image' | 'stamp';
type Picture = { url: string; bytes: Uint8Array; wPx: number; hPx: number };

/** 고른 서명(그만두면 null). */
export function pickSignature(): Promise<SignImage | null> {
  return new Promise((resolve) => {
    let picked: SignImage | null = null;
    const { box, close } = sheet(t('서명'), () => resolve(picked));
    const take = (sign: SignImage): void => {
      picked = sign;
      close();
    };
    const tabs = document.createElement('div');
    tabs.className = 'pdf-tabs';
    tabs.setAttribute('role', 'tablist');
    const body = document.createElement('div');
    body.className = 'pdf-sign-body';
    const labels: [Tab, string][] = [['saved', t('저장한 서명')], ['draw', t('그리기')], ['image', t('그림 파일')], ['stamp', t('도장')]];
    const show = (tab: Tab): void => {
      for (const b of tabs.querySelectorAll('button')) b.setAttribute('aria-pressed', String(b.dataset.tab === tab));
      body.replaceChildren();
      if (tab === 'saved') savedTab(body, take, () => show('saved'));
      else if (tab === 'draw') drawTab(body, take);
      else if (tab === 'image') imageTab(body, take);
      else stampTab(body, take);
    };
    for (const [tab, label] of labels) {
      const b = button(label, () => show(tab));
      b.dataset.tab = tab;
      tabs.append(b);
    }
    const row = document.createElement('div');
    row.className = 'dialog-buttons';
    row.append(button(t('취소'), close));
    box.append(tabs, body, row);
    show(readList().length ? 'saved' : 'draw');
  });
}

function savedTab(body: HTMLElement, take: (s: SignImage) => void, redraw: () => void): void {
  const list = readList();
  if (!list.length) {
    body.textContent = t('저장한 서명이 없습니다');
    return;
  }
  const strip = document.createElement('div');
  strip.className = 'pdf-sign-strip';
  list.forEach((s, i) => {
    const cell = document.createElement('div');
    const use = document.createElement('button');
    use.type = 'button';
    use.className = 'pdf-sign-thumb';
    use.setAttribute('aria-label', `${t('저장한 서명')} ${i + 1}`);
    const img = document.createElement('img');
    img.alt = '';
    img.src = s.url;
    use.append(img);
    use.addEventListener('click', () => take(s.sign));
    cell.append(use, button(t('지우기'), () => {
      forgetSignUrl(s.url);
      redraw();
    }));
    strip.append(cell);
  });
  body.append(strip);
}

function drawTab(body: HTMLElement, take: (s: SignImage) => void): void {
  const hint = document.createElement('div');
  hint.className = 'dialog-message';
  hint.textContent = t('마우스나 트랙패드로 눌러 끌어 서명하세요');
  const canvas = document.createElement('canvas');
  canvas.className = 'pdf-pad';
  const [W, H, ratio] = [440, 180, 3];
  canvas.width = W * ratio;
  canvas.height = H * ratio;
  const ctx = canvas.getContext('2d')!;
  ctx.scale(ratio, ratio);
  ctx.strokeStyle = INK;
  ctx.lineWidth = 2.5;
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';
  let ink: { x0: number; y0: number; x1: number; y1: number } | null = null;
  let last: [number, number] | null = null;
  const at = (e: PointerEvent): [number, number] => {
    const r = canvas.getBoundingClientRect();
    return [((e.clientX - r.left) * W) / r.width, ((e.clientY - r.top) * H) / r.height];
  };
  const line = (from: [number, number], to: [number, number]): void => {
    ctx.beginPath();
    ctx.moveTo(...from);
    ctx.lineTo(to[0] + 0.01, to[1]);
    ctx.stroke();
    for (const [x, y] of [from, to]) {
      ink = ink
        ? { x0: Math.min(ink.x0, x), y0: Math.min(ink.y0, y), x1: Math.max(ink.x1, x), y1: Math.max(ink.y1, y) }
        : { x0: x, y0: y, x1: x, y1: y };
    }
    insert.disabled = false;
  };
  canvas.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    canvas.setPointerCapture(e.pointerId);
    last = at(e);
    line(last, last);
  });
  canvas.addEventListener('pointermove', (e) => {
    if (!last) return;
    const next = at(e);
    line(last, next);
    last = next;
  });
  const end = (): void => {
    last = null;
  };
  canvas.addEventListener('pointerup', end);
  canvas.addEventListener('pointercancel', end);
  const insert = button(t('넣기'), () => {
    if (!ink) return;
    const pad = 8;
    const x = Math.max(0, ink.x0 - pad);
    const y = Math.max(0, ink.y0 - pad);
    const out = document.createElement('canvas');
    out.width = Math.round((Math.min(W, ink.x1 + pad) - x) * ratio);
    out.height = Math.round((Math.min(H, ink.y1 + pad) - y) * ratio);
    out.getContext('2d')!.drawImage(canvas, x * ratio, y * ratio, out.width, out.height, 0, 0, out.width, out.height);
    const url = out.toDataURL('image/png');
    saveSignUrl(url);
    take({ bytes: dataUrlToBytes(url), wPx: out.width, hPx: out.height });
  }, true);
  insert.disabled = true;
  const clear = button(t('모두 지우기'), () => {
    ctx.clearRect(0, 0, W, H);
    ink = null;
    insert.disabled = true;
  });
  const row = document.createElement('div');
  row.className = 'dialog-buttons';
  row.append(clear, insert);
  body.append(hint, canvas, row);
}

/** 그림 파일 → 투명 PNG. 붉은 도장이면 붉은 잉크만, 그 밖은 흰 바탕을 비운다. */
async function pictureSignature(file: File): Promise<(Picture & { stamp: boolean }) | null> {
  let bmp: ImageBitmap;
  try {
    bmp = await createImageBitmap(file, { imageOrientation: 'from-image' });
  } catch {
    return null;
  }
  const k = Math.min(1, 1000 / Math.max(bmp.width, bmp.height));
  const w = Math.max(1, Math.round(bmp.width * k));
  const h = Math.max(1, Math.round(bmp.height * k));
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const g = canvas.getContext('2d', { willReadFrequently: true })!;
  g.drawImage(bmp, 0, 0, w, h);
  bmp.close();
  const data = g.getImageData(0, 0, w, h);
  const red = extractRedInk(data.data, w, h);
  if (red) {
    canvas.width = red.w;
    canvas.height = red.h;
    g.putImageData(new ImageData(new Uint8ClampedArray(red.rgba), red.w, red.h), 0, 0);
  } else {
    // 밝은 바탕은 투명하게, 경계는 부드럽게.
    for (let i = 0; i < data.data.length; i += 4) {
      const lum = 0.299 * data.data[i] + 0.587 * data.data[i + 1] + 0.114 * data.data[i + 2];
      if (lum > 160) data.data[i + 3] = Math.min(data.data[i + 3], Math.max(0, Math.round(((210 - lum) / 50) * 255)));
    }
    g.putImageData(data, 0, 0);
  }
  const url = canvas.toDataURL('image/png');
  return { url, bytes: dataUrlToBytes(url), wPx: canvas.width, hPx: canvas.height, stamp: red !== null };
}

function preview(body: HTMLElement): HTMLImageElement {
  const view = document.createElement('div');
  view.className = 'pdf-sign-view';
  const img = document.createElement('img');
  img.alt = t('미리 보기');
  img.hidden = true;
  view.append(img);
  body.append(view);
  return img;
}

function imageTab(body: HTMLElement, take: (s: SignImage) => void): void {
  const file = document.createElement('input');
  file.type = 'file';
  file.accept = 'image/png,image/jpeg,image/webp';
  file.hidden = true;
  const choose = button(t('그림 고르기'), () => file.click());
  body.append(file, choose);
  const img = preview(body);
  let sign: (Picture & { stamp: boolean }) | null = null;
  const insert = button(t('넣기'), () => {
    if (!sign) return;
    saveSignUrl(sign.stamp ? sign.url.replace('data:image/png;base64,', STAMP_HEAD) : sign.url);
    take({ bytes: sign.bytes, wPx: sign.wPx, hPx: sign.hPx, ...(sign.stamp ? { wMm: STAMP_WIDTH_MM, desc: '도장' } : {}) });
  }, true);
  insert.disabled = true;
  file.addEventListener('change', async () => {
    const f = file.files?.[0];
    file.value = '';
    if (!f) return;
    sign = await pictureSignature(f);
    if (!sign) notice(t('그림을 읽지 못했습니다'));
    img.hidden = !sign;
    if (sign) img.src = sign.url;
    insert.disabled = !sign;
  });
  body.append(insert);
}

function stampTab(body: HTMLElement, take: (s: SignImage) => void): void {
  const input = document.createElement('input');
  input.className = 'pdf-stamp-name';
  input.maxLength = 12;
  input.placeholder = t('이름 (2~4자)');
  input.setAttribute('aria-label', t('도장에 새길 이름'));
  const shapes = document.createElement('div');
  shapes.className = 'pdf-tabs';
  let shape: StampShape = 'round';
  let png: Awaited<ReturnType<typeof renderStamp>> = null;
  let seq = 0;
  const hint = document.createElement('div');
  hint.className = 'dialog-message';
  hint.hidden = true;
  body.append(input, shapes, hint);
  const img = preview(body);
  const insert = button(t('넣기'), () => {
    if (!png) return;
    saveSignUrl(png.url.replace('data:image/png;base64,', STAMP_HEAD));
    take({ bytes: png.bytes, wPx: png.wPx, hPx: png.hPx, wMm: STAMP_WIDTH_MM, desc: '도장' });
  }, true);
  insert.disabled = true;
  const refresh = async (): Promise<void> => {
    const mine = ++seq;
    const name = stampName(input.value);
    // 도장 글꼴에 없는 글자(가나·키릴 등)는 만들지 않고 까닭을 알린다.
    const bad = stampUnsupported(input.value);
    hint.hidden = !bad.length;
    hint.textContent = bad.length
      ? tx('도장으로 만들 수 없는 글자입니다: {chars}. 그리기에서 서명해 주세요', { chars: bad.slice(0, 5).join('') })
      : '';
    const made = name && !bad.length ? await renderStamp(input.value, shape, 'myeongjo') : null;
    if (mine !== seq) return;
    png = made;
    img.hidden = !made;
    if (made) img.src = made.url;
    insert.disabled = !made;
  };
  for (const [value, label] of [['round', t('원형')], ['square', t('사각')]] as const) {
    const b = button(label, () => {
      shape = value;
      for (const other of shapes.querySelectorAll('button')) other.setAttribute('aria-pressed', String(other === b));
      void refresh();
    });
    b.setAttribute('aria-pressed', String(value === shape));
    shapes.append(b);
  }
  input.addEventListener('input', () => void refresh());
  body.append(insert);
}
