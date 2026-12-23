// 사본 붙여 보내기: 공유 시트의 [+ 사본 붙이기] → 사진 고르기·카메라 → 장마다 가리기 단계 →
// 가린 곳을 캔버스에 불투명 검정으로 구워 새 JPEG를 만든다(아래 원본 픽셀은 남지 않는다).
// 사진은 기기 밖으로 나가지 않는다. 좌표·크기 계산은 attach-pdf.ts(순수 함수).
import { withProgress } from './progress.ts';
import { t } from './i18n.ts';
import { fitInside } from './photo-crop.ts';
import { ATTACH_JPEG_QUALITY, attachSize, dragToNorm, normToPixels, type NormRect } from './attach-pdf.ts';
import './photo.css';

export type AttachDeps = {
  openSheet: (html: string, wire: (root: HTMLElement) => void) => void;
  closeSheet: () => void;
  toast: (msg: string) => void;
  /** 지금까지 붙인 JPEG들. 하나 더 붙을 때마다 새 목록을 알린다. */
  onChange: (jpegs: Uint8Array[]) => void;
  /** 시트를 마칠 때(다 됐어요·취소): 화면은 공유 시트로 돌아간다. */
  onClose: () => void;
};

const STAGE_BOX = { w: 300, h: 380 }; // 가리기 화면 그림이 들어갈 칸(CSS px)

/** 사본 고르기 시트. list는 지금까지 붙인 것. */
export function openAttachSheet(deps: AttachDeps, list: Uint8Array[]): void {
  deps.openSheet(
    `<h2>${t("사본 붙이기")}</h2>
     <p class="foot" style="margin-top:0">${t("신분증·통장 사본을 찍거나 골라 문서 뒤에 쪽으로 붙여요. 장마다 보이면 안 되는 곳을 먼저 가릴 수 있어요.")}</p>
     <div class="photo-choices">
       <button type="button" class="primary" data-act="pick">${t("사진 고르기")}</button>
       <button type="button" data-act="camera">${t("카메라")}</button>
     </div>
     <input type="file" accept="image/*" hidden data-act="pick-file">
     <input type="file" accept="image/*" capture="environment" hidden data-act="camera-file">
     ${list.length ? `<p class="foot att-count">${t("{n}장 붙였어요", { n: list.length })}</p>` : ''}
     <button type="button" class="mi-clear" data-act="close">${list.length ? t("다 됐어요") : t("취소")}</button>
     <p class="foot">${t("고른 사진은 이 기기 안에서만 다뤄요.")}</p>`,
    (root) => {
      for (const kind of ['pick', 'camera'] as const) {
        const file = root.querySelector<HTMLInputElement>(`[data-act="${kind}-file"]`)!;
        root.querySelector(`[data-act="${kind}"]`)!.addEventListener('click', () => file.click());
        file.addEventListener('change', () => {
          const f = file.files?.[0];
          file.value = '';
          if (f) void load(deps, list, f);
        });
      }
      root.querySelector('[data-act="close"]')!.addEventListener('click', () => { deps.closeSheet(); deps.onClose(); });
    },
  );
}

async function load(deps: AttachDeps, list: Uint8Array[], f: File): Promise<void> {
  let bmp: ImageBitmap | null = null;
  try {
    bmp = await withProgress({ title: t("사진을 읽는 중") }, () => createImageBitmap(f, { imageOrientation: 'from-image' }));
  } catch { /* 아래에서 알린다 */ }
  if (!bmp || bmp.width < 8 || bmp.height < 8) {
    bmp?.close();
    deps.toast(t("사진을 읽지 못했어요. 다른 사진을 골라 보세요"));
    return;
  }
  // 줄인 작업 그림 한 장을 캔버스에 만든다. 가리기도 이 그림 위에서 한다(원래 크기 픽셀은 더 들고 있지 않는다).
  const o = attachSize(bmp.width, bmp.height);
  const work = document.createElement('canvas');
  work.width = o.w; work.height = o.h;
  const g = work.getContext('2d')!;
  g.fillStyle = '#fff';
  g.fillRect(0, 0, o.w, o.h);
  g.imageSmoothingQuality = 'high';
  g.drawImage(bmp, 0, 0, o.w, o.h);
  bmp.close();
  showRedact(deps, list, work);
}

function showRedact(deps: AttachDeps, list: Uint8Array[], work: HTMLCanvasElement): void {
  const fr = fitInside(STAGE_BOX.w, STAGE_BOX.h, work.width / work.height);
  const sw = Math.round(fr.w), sh = Math.round(fr.h);
  deps.openSheet(
    `<h2>${t("{n}번째 사본", { n: list.length + 1 })}</h2>
     <p class="foot" style="margin-top:0">${t("주민번호 뒷자리·발급일을 가려 보세요. 손가락으로 끌어 사각형으로 덮어요.")}</p>
     <div class="photo-stage"><div class="att-stage" style="width:${sw}px;height:${sh}px"></div></div>
     <div class="sign-actions"><button type="button" data-act="undo" disabled>${t("되돌리기")}</button><button type="button" class="primary" data-act="ok">${t("그대로 붙이기")}</button></div>
     <button type="button" class="mi-clear" data-act="again">${t("다른 사진으로")}</button>`,
    (root) => {
      const stage = root.querySelector<HTMLElement>('.att-stage')!;
      const undo = root.querySelector<HTMLButtonElement>('[data-act="undo"]')!;
      const ok = root.querySelector<HTMLButtonElement>('[data-act="ok"]')!;
      const view = document.createElement('canvas'); // 화면에 보이는 그림(작업 그림을 그대로 복사)
      view.width = work.width; view.height = work.height;
      view.getContext('2d')!.drawImage(work, 0, 0);
      stage.appendChild(view);
      const boxes: NormRect[] = [];
      const els: HTMLElement[] = [];
      const place = (el: HTMLElement, r: NormRect) => {
        el.style.left = `${r.x * 100}%`; el.style.top = `${r.y * 100}%`;
        el.style.width = `${r.w * 100}%`; el.style.height = `${r.h * 100}%`;
      };
      const sync = () => {
        undo.disabled = boxes.length === 0;
        ok.textContent = boxes.length ? t("가렸어요") : t("그대로 붙이기");
      };

      // 한 손가락 끌기로 사각형. 포인터를 잡아 두어 손가락이 그림 밖으로 나가도 따라온다.
      let start: { x: number; y: number } | null = null;
      let live: HTMLElement | null = null;
      const local = (e: PointerEvent) => { const b = stage.getBoundingClientRect(); return { x: e.clientX - b.left, y: e.clientY - b.top, w: b.width, h: b.height }; };
      stage.addEventListener('pointerdown', (e) => {
        e.preventDefault();
        stage.setPointerCapture(e.pointerId);
        const p = local(e);
        start = { x: p.x, y: p.y };
        live = document.createElement('div');
        live.className = 'att-box';
        stage.appendChild(live);
      });
      stage.addEventListener('pointermove', (e) => {
        if (!start || !live) return;
        const p = local(e);
        const r = dragToNorm(start.x, start.y, p.x, p.y, p.w, p.h);
        if (r) { place(live, r); live.hidden = false; } else live.hidden = true;
      });
      const end = (e: PointerEvent, commit: boolean) => {
        if (!start || !live) return;
        const p = local(e);
        const r = commit ? dragToNorm(start.x, start.y, p.x, p.y, p.w, p.h) : null;
        if (r) { boxes.push(r); els.push(live); place(live, r); } else live.remove();
        start = null; live = null;
        sync();
      };
      stage.addEventListener('pointerup', (e) => end(e, true));
      stage.addEventListener('pointercancel', (e) => end(e, false));

      undo.addEventListener('click', () => { boxes.pop(); els.pop()?.remove(); sync(); });
      root.querySelector('[data-act="again"]')!.addEventListener('click', () => openAttachSheet(deps, list));
      ok.addEventListener('click', async () => {
        const jpeg = await withProgress({ title: t("사본을 만드는 중") }, () => burn(work, boxes));
        if (!jpeg) { deps.toast(t("사본을 만들지 못했어요. 다시 해 보세요")); return; }
        const next = [...list, jpeg];
        deps.onChange(next);
        openAttachSheet(deps, next);
      });
      sync();
    },
  );
}

/** 가릴 곳에 불투명 검정을 구워 JPEG로 인코딩한다. 구운 뒤의 캔버스에는 아래 픽셀이 남지 않는다. */
async function burn(work: HTMLCanvasElement, boxes: NormRect[]): Promise<Uint8Array | null> {
  const g = work.getContext('2d')!;
  g.fillStyle = '#000';
  for (const b of boxes) {
    const p = normToPixels(b, work.width, work.height);
    g.fillRect(p.x, p.y, p.w, p.h);
  }
  const blob = await new Promise<Blob | null>((res) => work.toBlob(res, 'image/jpeg', ATTACH_JPEG_QUALITY));
  if (!blob || blob.type !== 'image/jpeg') return null;
  return new Uint8Array(await blob.arrayBuffer());
}
