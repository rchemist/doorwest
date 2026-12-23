// 사진 도구: [사진 고르기 | 카메라] → 자르기 시트(칸 비율 고정, 끌기·확대) → 긴 변 1200px·JPEG 85%로 줄여
// 문서에 넣을 그림(SignImage)을 만든다. 사진은 기기 밖으로 나가지 않는다. 계산은 photo-crop.ts(순수 함수).
import type { SignImage } from './sign';
import { withProgress } from './progress';
import { PHOTO_JPEG_QUALITY, PHOTO_MAX_ZOOM, clampZoom, cropRect, fitInside, outputSize, panCenter, sanitizeRatio } from './photo-crop';
import { t } from './i18n.ts';
import './photo.css';

export const PHOTO_WIDTH_MM = 30; // 띄워 놓거나 PDF에 놓을 때 기본 폭(칸에 놓을 때는 칸에 맞춘다)

export type PhotoDeps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
  toast: (msg: string) => void;
  /** 자를 칸의 비율(폭÷높이). 문서에서 사진 칸을 찾았으면 그 비율, 아니면 null(3:4). */
  ratio: () => number | null;
  /** 자르기가 끝났을 때: 화면은 문서를 눌러 놓을 자리를 정하는 모드로 들어간다. */
  onReady: (photo: SignImage) => void;
};

export function openPhotoSheet(deps: PhotoDeps): void {
  deps.openSheet(
    `<h2>${t("사진")}</h2>
     <div class="photo-choices">
       <button type="button" class="primary" data-act="pick">${t("사진 고르기")}</button>
       <button type="button" data-act="camera">${t("카메라")}</button>
     </div>
     <input type="file" accept="image/*" hidden data-act="pick-file">
     <input type="file" accept="image/*" capture="user" hidden data-act="camera-file">
     <p class="foot">${t("고른 사진은 이 기기 안에서만 다뤄요. 문서에 넣을 때 크기를 줄여요.")}</p>`,
    (root) => {
      for (const kind of ['pick', 'camera'] as const) {
        const file = root.querySelector<HTMLInputElement>(`[data-act="${kind}-file"]`)!;
        root.querySelector(`[data-act="${kind}"]`)!.addEventListener('click', () => file.click());
        file.addEventListener('change', () => {
          const f = file.files?.[0];
          file.value = '';
          if (f) void load(deps, f);
        });
      }
    },
  );
}

async function load(deps: PhotoDeps, f: File): Promise<void> {
  let bmp: ImageBitmap | null = null;
  try {
    bmp = await withProgress({ title: t("사진을 읽는 중") }, () => createImageBitmap(f, { imageOrientation: 'from-image' }));
  } catch { /* 아래에서 알린다 */ }
  if (!bmp || bmp.width < 8 || bmp.height < 8) {
    bmp?.close();
    deps.toast(t("사진을 읽지 못했어요. 다른 사진을 골라 보세요"));
    return;
  }
  showCrop(deps, bmp);
}

const FRAME_BOX = { w: 280, h: 300 }; // 자르기 틀이 들어갈 칸(CSS px)

function showCrop(deps: PhotoDeps, bmp: ImageBitmap): void {
  const ratio = sanitizeRatio(deps.ratio());
  const fr = fitInside(FRAME_BOX.w, FRAME_BOX.h, ratio);
  const fw = Math.round(fr.w), fh = Math.round(fr.h);
  const dpr = Math.min(window.devicePixelRatio || 1, 3);
  deps.openSheet(
    `<h2>${t("사진 자르기")}</h2>
     <div class="photo-stage"><div class="photo-frame" style="width:${fw}px;height:${fh}px"><canvas width="${Math.round(fw * dpr)}" height="${Math.round(fh * dpr)}"></canvas></div></div>
     <label class="photo-zoom"><span>${t("확대")}</span><input type="range" min="1" max="${PHOTO_MAX_ZOOM}" step="0.01" value="1" aria-label="${t("확대")}"></label>
     <div class="sign-actions"><button type="button" data-act="again">${t("다시 고르기")}</button><button type="button" class="primary" data-act="insert">${t("넣기")}</button></div>
     <p class="foot">${t("끌어서 옮기고, 두 손가락이나 막대로 크게 해요. 틀 안이 문서에 들어가요.")}</p>`,
    (root) => {
      const frame = root.querySelector<HTMLElement>('.photo-frame')!;
      const canvas = frame.querySelector('canvas')!;
      const slider = root.querySelector<HTMLInputElement>('.photo-zoom input')!;
      // 시트를 그냥 닫아도(바깥을 눌러) 사진 비트맵을 돌려준다. 시트가 떼어지면 틀 크기가 0이 되어 알려 준다.
      new ResizeObserver((_, obs) => {
        if (frame.isConnected) return;
        try { bmp.close(); } catch { /* 이미 닫음 */ }
        obs.disconnect();
      }).observe(frame);
      const g = canvas.getContext('2d')!;
      let zoom = 1, cx = bmp.width / 2, cy = bmp.height / 2;

      const rect = () => cropRect(bmp.width, bmp.height, ratio, zoom, cx, cy);
      const draw = () => {
        const r = rect();
        cx = r.x + r.w / 2; cy = r.y + r.h / 2; // 경계로 당겨진 가운데를 기억한다
        g.fillStyle = '#fff';
        g.fillRect(0, 0, canvas.width, canvas.height);
        g.drawImage(bmp, r.x, r.y, r.w, r.h, 0, 0, canvas.width, canvas.height);
      };
      const setZoom = (z: number) => { zoom = clampZoom(z); slider.value = String(zoom); draw(); };
      slider.addEventListener('input', () => setZoom(Number(slider.value)));

      // 한 손가락 끌기 / 두 손가락 벌리기. 포인터를 잡아 두어 손가락이 틀 밖으로 나가도 따라온다.
      const pts = new Map<number, { x: number; y: number }>();
      let pinch = 0;
      const dist = () => { const [a, b] = [...pts.values()]; return Math.hypot(a.x - b.x, a.y - b.y); };
      frame.addEventListener('pointerdown', (e) => {
        e.preventDefault();
        frame.setPointerCapture(e.pointerId);
        pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
        if (pts.size === 2) pinch = dist();
      });
      frame.addEventListener('pointermove', (e) => {
        const p = pts.get(e.pointerId);
        if (!p) return;
        const dx = e.clientX - p.x, dy = e.clientY - p.y;
        p.x = e.clientX; p.y = e.clientY;
        if (pts.size >= 2) {
          const d = dist();
          if (pinch > 0 && d > 0) setZoom(zoom * (d / pinch));
          pinch = d;
        } else {
          const n = panCenter(cx, cy, dx, dy, rect().w / fw);
          cx = n.cx; cy = n.cy;
          draw();
        }
      });
      const up = (e: PointerEvent) => { pts.delete(e.pointerId); pinch = 0; };
      frame.addEventListener('pointerup', up);
      frame.addEventListener('pointercancel', up);

      root.querySelector('[data-act="again"]')!.addEventListener('click', () => { bmp.close(); openPhotoSheet(deps); });
      root.querySelector('[data-act="insert"]')!.addEventListener('click', async () => {
        const out = await withProgress({ title: t("사진을 줄이는 중") }, () => encode(bmp, rect()));
        if (!out) { deps.toast(t("사진을 줄이지 못했어요. 다시 해 보세요")); return; }
        bmp.close();
        deps.onReady({ ...out, wMm: PHOTO_WIDTH_MM, desc: '사진', fmt: 'jpg' });
        deps.closeSheet();
      });
      draw();
    },
  );
}

/** 잘라낸 부분을 긴 변 1200px 이하로 줄여 JPEG 85%로 인코딩한다(투명한 곳은 흰색). */
async function encode(bmp: ImageBitmap, r: { x: number; y: number; w: number; h: number }): Promise<{ bytes: Uint8Array; wPx: number; hPx: number } | null> {
  const o = outputSize(r.w, r.h);
  const c = document.createElement('canvas');
  c.width = o.w; c.height = o.h;
  const g = c.getContext('2d')!;
  g.fillStyle = '#fff';
  g.fillRect(0, 0, o.w, o.h);
  g.imageSmoothingQuality = 'high';
  g.drawImage(bmp, r.x, r.y, r.w, r.h, 0, 0, o.w, o.h);
  const blob = await new Promise<Blob | null>((res) => c.toBlob(res, 'image/jpeg', PHOTO_JPEG_QUALITY));
  if (!blob || blob.type !== 'image/jpeg') return null;
  return { bytes: new Uint8Array(await blob.arrayBuffer()), wPx: o.w, hPx: o.h };
}
