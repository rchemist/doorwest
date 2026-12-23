// 모서리 고치기 편집기: 쪽 정리 화면에서 원본 사진을 크게 띄워 네 꼭짓점을
// 끌어 맞춘 뒤 다시 자른다. 이 파일은 Tauri·네이티브·CSS를 모른다 — 사진 읽기·윤곽 찾기·자르기는
// 쪽 정리 화면이 의존으로 넣어 주고(시험에서 가짜를 꽂기 쉽게), 모양은 scan-review.css의 .cnr*이 맡는다
// (scan-review.ts가 이미 읽는 파일이므로 여기서 따로 읽지 않는다 — node 단위 시험이 이 파일을 그대로 읽는다).
// 기하 도우미(insetQuad·isConvexQuad·movedQuad·canPlaceQuad)는 순수라 fixtures/scan-corners.test.mjs가 부른다.
import { t } from './i18n.ts';

/** 사각형 네 꼭짓점: [x0,y0, x1,y1, x2,y2, x3,y3](왼위→오위→오아→왼아), 사진 기준 0~1. */
export type Quad = readonly number[];

/** 사진 전체에서 margin만큼 물린 기본 사각형(윤곽을 못 찾았을 때의 출발점, 기본 안쪽 5%). */
export function insetQuad(margin = 0.05): Quad {
  return [margin, margin, 1 - margin, margin, 1 - margin, 1 - margin, margin, 1 - margin];
}

/** 세 점 a→b→c의 바늘곱(외적). > 0이면 왼쪽으로 도는(반시계) 꺾임, < 0이면 오른쪽. */
function cross(x0: number, y0: number, x1: number, y1: number, x2: number, y2: number): number {
  return (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
}

/** 네 꼭짓점이 볼록한 사각형인지. 오목한 잎사귀·한 점으로 몰린 찌그러짐은 거짓이다.
 * 꺾임 부호가 한쪽만 나와야 볼록이고(0은 무시), 면적 최소치(0..1 좌표라 한 변 1% 꼴)로
 * 완전히 찌그러진 것도 막는다. */
export function isConvexQuad(q: Quad): boolean {
  const EPS = 1e-7;
  let pos = false;
  let neg = false;
  let twice = 0; // 신발끈 공식의 두 배 면적(부호 있는)
  for (let i = 0; i < 4; i++) {
    const a = i * 2;
    const b = ((i + 1) % 4) * 2;
    const c = ((i + 2) % 4) * 2;
    const cr = cross(q[a], q[a + 1], q[b], q[b + 1], q[c], q[c + 1]);
    if (cr > EPS) pos = true;
    else if (cr < -EPS) neg = true;
    if (pos && neg) return false;
    twice += q[a] * q[b + 1] - q[b] * q[a + 1];
  }
  return Math.abs(twice) >= 2e-4;
}

/** i번 꼭짓점을 (x, y)로 옮긴 새 사각형. 좌표는 사진 안(0..1)으로 잘라 넣는다.
 * 원래 배열을 바꾸지 않는다(마지막 볼록 자리를 유지하려고). */
export function movedQuad(q: Quad, i: number, x: number, y: number): Quad {
  const clamp = (v: number) => Math.min(1, Math.max(0, v));
  const out = q.slice();
  out[i * 2] = clamp(x);
  out[i * 2 + 1] = clamp(y);
  return out;
}

/** 옮긴 자리가 볼록을 유지하는지(끌기·화살표가 같은 판정을 쓰게). */
export function canPlaceQuad(q: Quad, i: number, x: number, y: number): boolean {
  return isConvexQuad(movedQuad(q, i, x, y));
}

export type CornersDeps = {
  /** 원본 사진 경로(표시·윤곽·다시 자르기의 원본). */
  photo: string;
  /** 마지막으로 적용한 사각형. 있으면 윤곽을 다시 찾지 않고 이것부터 시작한다(다시 열기). */
  initialQuad: Quad | null;
  /** 사진에서 쪽 윤곽을 찾는다(Rust scan_detect). 못 찾으면 null. */
  detect: () => Promise<Quad | null>;
  /** 네 꼭짓점으로 다시 자른 새 JPEG 경로(Rust scan_crop, 느리면 진행 카드). */
  crop: (quad: Quad) => Promise<string>;
  /** 사진 등 scan-tmp 안 JPEG의 바이트. */
  readBytes: (path: string) => Promise<Uint8Array>;
  /** 실패 알림(쪽 정리 화면과 같은 토스트). */
  toast: (msg: string) => void;
};

export type CornersResult =
  | { done: false } // [취소]: 아무것도 바꾸지 않는다
  | { done: true; quad: Quad; path: string }; // [적용]: 맞춘 사각형과 새로 잘린 JPEG 경로

/** 확대경 지름(px)과 배율(화면 기준), 화살표 한 번의 이동(1%). */
const LOUPE_PX = 110;
const LOUPE_ZOOM = 2.5;
const STEP = 0.01;

/** 모서리 고치기 편집기를 띄우고 [적용]([취소])를 누를 때까지 기다린다. 닫으면 화면을 거둔다. */
export function openCornersEditor(deps: CornersDeps): Promise<CornersResult> {
  return new Promise((resolve) => {
    let quad: Quad | null = null; // 지금 맞춰 보고 있는 꼭짓점(사진 기준 0..1)
    let drag = -1; // 끌고 있는 꼭짓점 번호(없으면 -1)
    let busy = false; // 다시 찾기·적용이 도는 동안 다른 동작을 막는다
    let url = ''; // 사진 blob 주소(거둘 때 거둔다)
    let scale = 0; // 사진이 화면에 맞춰진 배율(화면 px / 사진 px)

    const root = document.createElement('div');
    root.id = 'corners-editor';
    root.className = 'cnr';
    root.setAttribute('role', 'dialog');
    root.setAttribute('aria-modal', 'true');
    root.setAttribute('aria-label', t("모서리 고치기"));
    root.tabIndex = -1;
    root.innerHTML = `
      <header class="cnr-bar">
        <button type="button" class="cnr-btn" data-act="cancel">${t("취소")}</button>
        <span class="cnr-title">${t("모서리 고치기")}</span>
        <button type="button" class="cnr-btn" data-act="find">${t("다시 찾기")}</button>
      </header>
      <div class="cnr-body">
        <div class="cnr-stage">
          <img class="cnr-photo" alt="" draggable="false">
          <svg class="cnr-quad" aria-hidden="true"><polygon class="cnr-quad-fill"></polygon><polyline class="cnr-quad-line"></polyline></svg>
          <button type="button" class="cnr-h" data-i="0" aria-label="${t("왼쪽 위 모서리")}"></button>
          <button type="button" class="cnr-h" data-i="1" aria-label="${t("오른쪽 위 모서리")}"></button>
          <button type="button" class="cnr-h" data-i="2" aria-label="${t("오른쪽 아래 모서리")}"></button>
          <button type="button" class="cnr-h" data-i="3" aria-label="${t("왼쪽 아래 모서리")}"></button>
        </div>
      </div>
      <footer class="cnr-foot">
        <button type="button" class="cnr-apply" data-act="apply">${t("적용")}</button>
      </footer>
      <div class="cnr-loupe" hidden><canvas width="220" height="220"></canvas></div>`;
    document.body.appendChild(root);

    const stage = root.querySelector<HTMLElement>('.cnr-stage')!;
    const img = root.querySelector<HTMLImageElement>('.cnr-photo')!;
    const quadSvg = root.querySelector<SVGSVGElement>('.cnr-quad')!;
    const fill = root.querySelector<SVGPolygonElement>('.cnr-quad-fill')!;
    const line = root.querySelector<SVGPolylineElement>('.cnr-quad-line')!;
    const loupe = root.querySelector<HTMLElement>('.cnr-loupe')!;
    const loupeCv = loupe.querySelector<HTMLCanvasElement>('canvas')!;
    const loupeG = loupeCv.getContext('2d')!;
    const findBtn = root.querySelector<HTMLButtonElement>('[data-act="find"]')!;
    const applyBtn = root.querySelector<HTMLButtonElement>('[data-act="apply"]')!;
    const handles = [...root.querySelectorAll<HTMLButtonElement>('.cnr-h')];

    const backHook = window as unknown as { __dwScanReviewBack?: () => void };
    const prevBack = backHook.__dwScanReviewBack; // 쪽 정리 화면의 뒤로 — 편집기 동안만 대신하고 닫히면 돌려준다
    const cancel = () => finish({ done: false });

    function finish(result: CornersResult) {
      window.removeEventListener('resize', layout);
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', endDrag);
      window.removeEventListener('pointercancel', endDrag);
      if (backHook.__dwScanReviewBack === cancel) backHook.__dwScanReviewBack = prevBack;
      URL.revokeObjectURL(url);
      root.remove();
      resolve(result);
    }

    /** 사진을 화면에 맞춘다(여백 32·24px). 크기가 정해지면 꼭짓점을 다시 놓는다. */
    function layout() {
      if (!img.naturalWidth || !img.naturalHeight) return;
      const body = root.querySelector<HTMLElement>('.cnr-body')!;
      const availW = Math.max(0, body.clientWidth - 32);
      const availH = Math.max(0, body.clientHeight - 24);
      scale = Math.min(availW / img.naturalWidth, availH / img.naturalHeight);
      stage.style.width = `${Math.max(1, Math.round(img.naturalWidth * scale))}px`;
      stage.style.height = `${Math.max(1, Math.round(img.naturalHeight * scale))}px`;
      draw();
    }

    /** 지금 사각형을 그린다: 윤곽 선과 네 손잡이 자리. */
    function draw() {
      if (!quad) return;
      const q = quad;
      const w = stage.clientWidth;
      const h = stage.clientHeight;
      const pts = [0, 2, 4, 6].map((i) => `${(q[i] * w).toFixed(1)},${(q[i + 1] * h).toFixed(1)}`).join(' ');
      fill.setAttribute('points', pts);
      line.setAttribute('points', pts);
      for (const hd of handles) {
        const i = Number(hd.dataset.i);
        hd.style.left = `${(q[i * 2] * w).toFixed(1)}px`;
        hd.style.top = `${(q[i * 2 + 1] * h).toFixed(1)}px`;
      }
    }

    // ── 끌기: 손잡이에서 pointerdown → 창에서 move/up(끌기를 놓치지 않게. 시험이 가짜 포인터를
    // 창에 직접 보내므로 setPointerCapture를 쓰지 않는다). 오목해지면 마지막 볼록 자리를 유지한다. ──
    function stagePoint(e: PointerEvent): [number, number] {
      const r = stage.getBoundingClientRect();
      return [(e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height];
    }
    function beginDrag(i: number, e: PointerEvent) {
      if (busy || drag !== -1) return;
      e.preventDefault();
      drag = i;
      moveDrag(e);
    }
    function moveDrag(e: PointerEvent) {
      if (drag === -1 || !quad) return;
      const [x, y] = stagePoint(e);
      const next = movedQuad(quad, drag, x, y);
      if (isConvexQuad(next)) {
        quad = next;
        draw();
      }
      drawLoupe(e.clientX, e.clientY);
    }
    function endDrag() {
      if (drag === -1) return;
      drag = -1;
      loupe.hidden = true;
    }
    function onMove(e: PointerEvent) {
      if (drag !== -1) moveDrag(e);
    }
    for (const hd of handles) {
      hd.addEventListener('pointerdown', (e) => beginDrag(Number(hd.dataset.i), e));
      hd.addEventListener('keydown', (e) => keyMove(Number(hd.dataset.i), e));
    }
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', endDrag);
    window.addEventListener('pointercancel', endDrag);

    /** 확대경: 끌고 있는 꼭짓점 주변을 화면 배율의 2.5배로 보인다. 손가락에서 먼 쪽(화면 반대편)에 띄운다. */
    function drawLoupe(px: number, py: number) {
      if (drag === -1 || !quad || !img.naturalWidth || !scale) return;
      const srcW = LOUPE_PX / (LOUPE_ZOOM * scale); // 사진 px 기준으로 보는 폭(정사각 영역)
      const cx = quad[drag * 2] * img.naturalWidth;
      const cy = quad[drag * 2 + 1] * img.naturalHeight;
      const sx = Math.min(Math.max(0, cx - srcW / 2), Math.max(0, img.naturalWidth - srcW));
      const sy = Math.min(Math.max(0, cy - srcW / 2), Math.max(0, img.naturalHeight - srcW));
      loupeG.fillStyle = '#222';
      loupeG.fillRect(0, 0, loupeCv.width, loupeCv.height);
      loupeG.drawImage(img, sx, sy, srcW, srcW, 0, 0, loupeCv.width, loupeCv.height);
      loupe.hidden = false;
      const r = LOUPE_PX / 2;
      const lx = Math.min(Math.max(px, r + 8), window.innerWidth - r - 8);
      const ly = py <= window.innerHeight / 2 ? py + r + 72 : py - r - 72; // 손가락이 아래쪽이면 위에, 위쪽이면 아래에
      loupe.style.left = `${Math.round(lx - r)}px`;
      loupe.style.top = `${Math.round(Math.min(Math.max(ly, r + 8), window.innerHeight - r - 8) - r)}px`;
    }

    /** 화살표로 집중한 손잡이를 1%씩 옮긴다(접근성). 볼록을 깨는 자리면 무시한다. */
    function keyMove(i: number, e: KeyboardEvent) {
      if (!quad || busy) return;
      const dx = e.key === 'ArrowLeft' ? -STEP : e.key === 'ArrowRight' ? STEP : 0;
      const dy = e.key === 'ArrowUp' ? -STEP : e.key === 'ArrowDown' ? STEP : 0;
      if (!dx && !dy) return;
      const next = movedQuad(quad, i, quad[i * 2] + dx, quad[i * 2 + 1] + dy);
      if (!isConvexQuad(next)) return;
      e.preventDefault();
      quad = next;
      draw();
    }

    function onKey(e: KeyboardEvent) {
      if (e.key === 'Escape') {
        e.preventDefault();
        cancel();
      }
    }
    window.addEventListener('keydown', onKey);

    // ── 단추: [취소]·[다시 찾기]·[적용]. 하드웨어 뒤로(Android)도 [취소]와 같다. ──
    root.querySelector('[data-act="cancel"]')!.addEventListener('click', cancel);
    findBtn.addEventListener('click', () => void findCorners());
    applyBtn.addEventListener('click', () => void apply());
    /** [다시 찾기]: 사진에서 윤곽을 다시 찾는다. 못 찾으면 지금 사각형을 둔 채 알린다. */
    async function findCorners() {
      if (busy) return;
      busy = true;
      findBtn.disabled = true;
      try {
        const q = await deps.detect();
        if (q) {
          quad = [...q];
          draw();
        } else deps.toast(t("모서리를 찾지 못했어요"));
      } catch {
        deps.toast(t("모서리를 찾지 못했어요"));
      } finally {
        busy = false;
        findBtn.disabled = false;
      }
    }
    /** [적용]: 네 꼭짓점으로 다시 자른다. 실패하면 알리고 편집기를 열어 둔다(다시 맞춰 볼 수 있게). */
    async function apply() {
      if (busy || !quad) return;
      busy = true;
      applyBtn.disabled = true;
      try {
        const path = await deps.crop(quad);
        finish({ done: true, quad, path });
      } catch {
        deps.toast(t("다시 자르지 못했어요"));
        busy = false;
        applyBtn.disabled = false;
      }
    }

    // ── 열기: 사진을 읽어 화면에 맞추고, 마지막 사각형이 없으면 윤곽을 찾는다(못 찾으면 안쪽 5%). ──
    void (async () => {
      try {
        const bytes = await deps.readBytes(deps.photo);
        url = URL.createObjectURL(new Blob([bytes as BlobPart], { type: 'image/jpeg' }));
        img.src = url;
        await img.decode();
      } catch {
        deps.toast(t("사진을 읽지 못했어요"));
        finish({ done: false });
        return;
      }
      window.addEventListener('resize', layout);
      layout();
      if (deps.initialQuad) {
        quad = [...deps.initialQuad];
        draw();
        root.focus();
        return;
      }
      try {
        const q = await deps.detect();
        quad = q ? [...q] : [...insetQuad()];
      } catch {
        quad = [...insetQuad()];
      }
      draw();
      root.focus();
    })();
  });
}
