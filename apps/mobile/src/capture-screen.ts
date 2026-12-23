// 자체 촬영 화면: 네이티브 미리보기를 웹뷰 뒤에 깔고 웹이 위를 그린다(투명 겹치기).
// 윤곽 그리기·안내 한 줄·단추는 전부 여기서. 자동 촬영 판정은 capture-auto.ts(순수), 카메라 다리는 scan-camera.ts가 맡는다.
// 찍으면 뒤에서 scan_crop으로 원근 자르기를 만들어 썸네일·기본 쪽으로 쓴다. 책 두 쪽 모드에서는
// scan_split으로 펼침을 접힘에서 가른다. 사진 가져오기는 scan_put(base64)으로 임시 폴더에
// 쓴다. 이 화면은 Tauri 명령 scan_crop·scan_read·scan_split·scan_put만 부른다.
// 검토 화면과 PDF 만들기는 scan.ts가 이어 받는다.
import './scan-review.css';
import { invoke } from '@tauri-apps/api/core';
import { t } from './i18n.ts';
import { toBase64 } from './docs.ts';
import { withProgress } from './progress.ts';
import {
  step,
  initialState,
  applyShot,
  type CamQuad,
  type CamFrame,
  type CaptureAutoState,
  type CaptureHint,
} from './capture-auto.ts';
import { openCamera, openAppSettings, type CamSession, type CamShot } from './scan-camera.ts';
import type { StoreLike } from './scan-review.ts';

/** 찍어 모은 한 쪽. base는 검토 화면의 기본 경로(카메라 쪽은 잘라 둔 JPEG, 사진에서 가져온 쪽은 `picked:<n>` 표식),
 * photo는 펴기가 원본 사진을 펴게 할 경로(카메라 쪽만), bytes는 네이티브 경로가 없는 쪽의 JPEG 바이트다. */
export type CapturePage = { base: string; photo: string | null; quad: CamQuad | null; bytes?: Uint8Array };

/** 촬영 화면의 끝: unavailable(카메라 없음 → OS 스캐너로), cancel(버림·닫기), 또는 모은 쪽과 책 두 쪽 표식. */
export type CaptureResult =
  | { done: false; why: 'unavailable' | 'cancel' }
  | { done: true; book: boolean; pages: CapturePage[] };

export type CaptureDeps = {
  /** 자동 촬영 켬·책 두 쪽 같은 마지막 선택을 기억한다(main.ts와 같은 저장소). */
  store: StoreLike;
  /** 못 찍었을 때의 알림(main.ts와 같은 토스트). */
  toast: (msg: string) => void;
  /** 시험이 가짜를 꽂는 길. 기본은 환경을 고른다(가짜 → Android 다리 → iOS 명령 → 없음). */
  camera?: () => CamSession;
};

const AUTO_KEY = 'dw.scanAuto'; // 자동 촬영 마지막 선택('1'·'0', 기본 켬). SCAN_CONSENT_KEY와 같은 저장소 규모
/** 자동 촬영 세기(0.5초)와 안내(1.5초)는 상태 기계와 값을 맞춘다(capture-auto.ts). */
const COUNTDOWN_MS = 500;

/** 촬영 화면을 띄우고 [완료]([닫기]) 때까지 기다린다. 끝나면 미리보기를 거두고 WebView를 불투명으로 되돌린다. */
export function openCaptureScreen(deps: CaptureDeps): Promise<CaptureResult> {
  return new Promise((resolve) => {
    const session = (deps.camera ?? openCamera)();
    const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

    // ── 지금까지의 쪽 ──
    const pages: CapturePage[] = [];
    let pickedSeq = 0; // 사진에서 가져온 쪽의 표식 번호
    let book = false; // 책 두 쪽 모드: 찍으면 접힘에서 가라 왼쪽·오른쪽 두 쪽으로 넣는다
    let auto = deps.store.get(AUTO_KEY) !== '0'; // 기본 켬
    let torchOn = false;
    let autoState: CaptureAutoState = initialState();
    let lastQuad: CamQuad | null = null; // 그리기용 최근 윤곽
    let unframes: (() => void) | null = null;
    let shooting = false;
    let thumbUrls: string[] = []; // [완료] 썸네일로 만든 blob 주소(거둘 때 거둔다)
    let hintTimer: ReturnType<typeof setTimeout> | null = null;

    // ── 화면 골격 ──
    const root = document.createElement('div');
    root.id = 'capture-screen';
    root.className = 'cap-screen'; // `.cap`은 캡슐 단추 클래스(app.css)와 겹치면 안 된다
    root.setAttribute('role', 'dialog');
    root.setAttribute('aria-modal', 'true');
    root.setAttribute('aria-label', t("카메라"));
    root.tabIndex = -1;
    root.innerHTML = `
      <svg class="cap-quad" aria-hidden="true"><polygon class="cap-quad-line"></polygon><path class="cap-corner" d=""></path><path class="cap-corner" d=""></path><path class="cap-corner" d=""></path><path class="cap-corner" d=""></path></svg>
      <div class="cap-flash" aria-hidden="true" hidden></div>
      <div class="cap-top">
        <button type="button" class="cap-topbtn" data-act="close" aria-label="${t("닫기")}"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg><span>${t("닫기")}</span></button>
        <button type="button" class="cap-auto" data-act="auto" aria-pressed="true"><span class="cap-auto-dot" aria-hidden="true"></span><span>${t("자동 촬영")}</span></button>
        <button type="button" class="cap-topbtn" data-act="torch" aria-pressed="false" aria-label="${t("손전등")}"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"><path d="M13 2L4 14h7l-1 8 9-12h-7z"/></svg><span>${t("손전등")}</span></button>
      </div>
      <div class="cap-view">
        <p class="cap-hint" aria-live="polite"></p>
      </div>
      <div class="cap-bottom">
        <div class="cap-modes" role="radiogroup" aria-label="${t("촬영 모드")}">
          <button type="button" data-act="mode-single" aria-pressed="true">${t("한 쪽")}</button>
          <button type="button" data-act="mode-book" aria-pressed="false">${t("책 두 쪽")}</button>
        </div>
        <div class="cap-ops">
          <div class="cap-left">
            <button type="button" class="cap-import" data-act="pick" aria-label="${t("사진에서 가져오기")}"><span class="cap-import-tile"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="10" r="2"/><path d="M21 16l-5-5-9 9"/></svg></span><span>${t("사진")}</span></button>
            <button type="button" class="cap-stack" data-act="thumb" hidden><span class="cap-stack-back" aria-hidden="true"></span><span class="cap-stack-top" aria-hidden="true"><img class="cap-done-thumb" alt="" hidden></span><span class="cap-done-count" aria-hidden="true"></span></button>
          </div>
          <button type="button" class="cap-shutter" data-act="shoot" aria-label="${t("찍기")}"><svg class="cap-ring" viewBox="0 0 84 84" aria-hidden="true"><circle class="cap-ring-bar" cx="42" cy="42" r="40"/></svg></button>
          <button type="button" class="cap-done" data-act="done" disabled hidden><span class="cap-done-label">${t("완료")}</span></button>
        </div>
        <input type="file" accept="image/*" multiple hidden data-act="pick-file">
      </div>`;
    document.body.appendChild(root);

    // ── 자주 쓰는 골격 참조 ──
    const hintEl = root.querySelector<HTMLElement>('.cap-hint')!;
    const quadLine = root.querySelector<SVGPolygonElement>('.cap-quad-line')!;
    const quadCorners = [...root.querySelectorAll<SVGPathElement>('.cap-corner')];
    const quadSvg = root.querySelector<SVGSVGElement>('.cap-quad')!;
    const flashEl = root.querySelector<HTMLElement>('.cap-flash')!;
    const ringBar = root.querySelector<SVGCircleElement>('.cap-ring-bar')!;
    const doneBtn = root.querySelector<HTMLButtonElement>('[data-act="done"]')!;
    const doneCount = root.querySelector<HTMLElement>('.cap-done-count')!;
    const doneThumb = root.querySelector<HTMLImageElement>('.cap-done-thumb')!;
    const importBtn = root.querySelector<HTMLButtonElement>('[data-act="pick"]')!;
    const stackBtn = root.querySelector<HTMLButtonElement>('[data-act="thumb"]')!;
    const pickFile = root.querySelector<HTMLInputElement>('[data-act="pick-file"]')!;
    const RING_C = 2 * Math.PI * 40; // 세기 고리(둥근 진행 표시)의 둘레
    ringBar.style.strokeDasharray = String(RING_C);

    // ── 끝내기: 미리보기를 거두고 WebView를 불투명으로 되돌린다(어떤 길로 끝나도 한 곳에서) ──
    function finish(result: CaptureResult, opened: boolean) {
      if (backHook.__dwScanReviewBack === onBack) delete backHook.__dwScanReviewBack;
      unframes?.();
      unframes = null;
      if (opened) session.close();
      document.documentElement.classList.remove('camera-on');
      for (const u of thumbUrls) URL.revokeObjectURL(u);
      thumbUrls = [];
      if (hintTimer) clearTimeout(hintTimer);
      root.remove();
      resolve(result);
    }

    // ── 그리기: 윤곽(얇은 흰 선 + 네 모서리 굵은 괄호, 채움·펄스 없음)·안내 한 줄·세기 고리 ──
    function drawQuad(q: CamQuad | null) {
      if (!q) {
        quadSvg.style.display = 'none';
        return;
      }
      quadSvg.style.display = '';
      const w = window.innerWidth;
      const h = window.innerHeight;
      const v = [0, 2, 4, 6].map((i) => [q[i] * w, q[i + 1] * h]);
      quadLine.setAttribute('points', v.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' '));
      // 모서리마다 이웃 꼭짓점 쪽으로 26px씩 꺾은 갈고리(M—V—L)를 그린다(회전을 따라간다)
      const L = 26;
      for (let i = 0; i < 4; i++) {
        const [x, y] = v[i];
        const arms = [v[(i + 3) % 4], v[(i + 1) % 4]].map(([nx, ny]) => {
          const dx = nx - x, dy = ny - y;
          const len = Math.hypot(dx, dy) || 1;
          return [x + (dx / len) * L, y + (dy / len) * L];
        });
        quadCorners[i]?.setAttribute('d',
          `M ${arms[0][0].toFixed(1)} ${arms[0][1].toFixed(1)} L ${x.toFixed(1)} ${y.toFixed(1)} L ${arms[1][0].toFixed(1)} ${arms[1][1].toFixed(1)}`);
      }
    }
    /** 안내 한 줄: 찍은 직후만 미리보기 위쪽 어두운 알약, 나머지는 아래 흰 글자(그림자). */
    function renderHint(text: string, shot: boolean) {
      hintEl.textContent = text;
      hintEl.classList.toggle('cap-hint-shot', shot);
    }
    function setHint(h: CaptureHint) {
      if (!auto) { renderHint('', false); return; }
      if (h === 'shot') renderHint(t("{n}장 찍었어요 · 다음 쪽을 비춰 주세요", { n: pages.length }), true);
      else if (h === 'hold') renderHint(t("그대로 잠깐 멈춰 주세요"), false);
      else if (lastQuad === null) renderHint(t("종이가 화면 안에 다 들어오게 해 주세요"), false);
      else renderHint('', false);
    }
    function drawRing() {
      const from = autoState.countdownFrom;
      if (!auto || from === null) {
        ringBar.style.opacity = '0';
        return;
      }
      const p = Math.min(1, Math.max(0, (performance.now() - from) / COUNTDOWN_MS));
      ringBar.style.opacity = '';
      ringBar.style.strokeDashoffset = String(RING_C * (1 - p));
    }
    /** 왼쪽 묶음(사진 타일 ↔ 찍은 쪽 겹썸네일+개수)과 오른쪽 [완료] 알약. */
    function updateDone() {
      const n = pages.length;
      doneCount.textContent = n > 0 ? String(n) : '';
      doneBtn.disabled = n === 0;
      doneBtn.hidden = n === 0; // 첫 장 전에는 오른쪽이 빈다(목업 Live)
      importBtn.hidden = n > 0; // 찍은 뒤 왼쪽은 겹썸네일로 바뀐다(목업 Shot)
      stackBtn.hidden = n === 0;
      if (n > 0) stackBtn.setAttribute('aria-label', t("찍은 {n}장 보기", { n }));
    }
    function setThumb(bytes: Uint8Array) {
      const u = URL.createObjectURL(new Blob([bytes as BlobPart], { type: 'image/jpeg' }));
      thumbUrls.push(u);
      doneThumb.src = u;
      doneThumb.hidden = false;
    }
    /** 마지막 쪽의 바이트를 읽어 [완료] 썸네일을 바꾼다. 실패해도 개수는 그대로 둔다. */
    async function updateThumb() {
      const last = pages[pages.length - 1];
      if (!last) return;
      try {
        if (last.bytes) { setThumb(last.bytes); return; }
        setThumb(new Uint8Array(await invoke<ArrayBuffer>('scan_read', { path: last.base })));
      } catch { /* 썸네일 없이 개수만 */ }
    }

    // ── 찍기: 수동·자동이 함께 쓰는 길. 찍은 뒤 뒤에서 원근 자르기를 만든다(촬영을 막지 않게) ──
    function flash() {
      if (reducedMotion) return; // 줄인 움직임이면 번쩍을 생략한다
      flashEl.hidden = false;
      flashEl.classList.remove('run');
      void flashEl.offsetWidth; // 같은 틱 재시작을 위해 되감는다
      flashEl.classList.add('run');
    }
    /** 찍은 직후(수동·자동 공통): 상태 기계에도 "이 쪽은 찍었다"를 적는다(같은 쪽 두 번 찍지 않기).
     * anchor는 막을 윤곽 — 자동은 셔터가 열린 순간의 것(step이 발사 때 걸어 둔 shotQuad),
     * 수동은 지금 보이는 것이다. 셔터 대기 중에 다음 쪽으로 넘어갔어도 막는 쪽이
     * 바뀌지 않게 한다(applyShot). undefined면(사진 가져오기) 막음은 그대로 둔다.
     * 자동이 꺼져 있으면 기계가 프레임을 못 돌리므로 안내를 스스로 1.5초 뒤에 거둔다. */
    function noteShot(anchor: CamQuad | null | undefined) {
      autoState = applyShot(autoState, anchor, lastQuad, performance.now());
      renderHint(t("{n}장 찍었어요 · 다음 쪽을 비춰 주세요", { n: pages.length }), true);
      if (!auto) {
        if (hintTimer) clearTimeout(hintTimer);
        hintTimer = setTimeout(() => { renderHint('', false); }, 1500);
      }
      drawRing();
    }
    async function doShoot(anchor: CamQuad | null | undefined) {
      if (shooting) return;
      shooting = true;
      flash();
      let shot: CamShot;
      try {
        shot = await session.shoot();
      } catch {
        shooting = false;
        deps.toast(t("촬영하지 못했어요"));
        return;
      }
      shooting = false;
      if (book) {
        // 책 두 쪽: 펼침 한 장을 가운데 접힘에서 가라
        // 왼쪽·오른쪽 두 쪽으로 넣는다(검토 화면 순서도 왼쪽이 먼저). 반쪽마다
        // 찍은 쪽과 같이 scan_crop으로 기본 쪽을 다시 만든다. 못 가르면(깨진 사진
        // 같은 입력만 `null`이다) 찍은 그대로 한 쪽으로 넣는다.
        const halves = await splitShot(shot.path);
        if (halves) {
          for (const base of halves) {
            pages.push({ base, photo: base, quad: null });
          }
          updateDone();
          noteShot(anchor);
          for (const half of pages.slice(-2)) {
            await cropInto(half);
          }
          void updateThumb();
          return;
        }
      }
      const pg: CapturePage = { base: shot.path, photo: shot.path, quad: shot.quad };
      pages.push(pg);
      updateDone();
      noteShot(anchor);
      // 윤곽이 없으면(Android는 사진 윤곽을 주지 않는다) Rust가 사진에서 다시 찾아 자른다.
      await cropInto(pg);
      void updateThumb();
    }

    // ── 프레임: 자동 촬영이 켜져 있을 때만 상태 기계를 돌린다(끄면 수동만) ──
    const onFrame = (f: CamFrame) => {
      lastQuad = f.quad;
      drawQuad(f.quad);
      if (!auto) return;
      const r = step(autoState, f, performance.now());
      autoState = r.state;
      setHint(r.hint);
      drawRing();
      if (r.shoot && !shooting) void doShoot(r.state.shotQuad ?? null);
    };

    // ── 위 줄 단추: 닫기 · 손전등 · 자동 촬영 ──
    const backHook = window as unknown as { __dwScanReviewBack?: () => void };
    const closeBtn = root.querySelector<HTMLButtonElement>('[data-act="close"]')!;
    const torchBtn = root.querySelector<HTMLButtonElement>('[data-act="torch"]')!;
    const autoBtn = root.querySelector<HTMLButtonElement>('[data-act="auto"]')!;
    torchBtn.addEventListener('click', () => {
      torchOn = !torchOn;
      torchBtn.setAttribute('aria-pressed', String(torchOn));
      session.torch(torchOn);
    });
    autoBtn.setAttribute('aria-pressed', String(auto)); // 기억된 선택을 캡슐에 바로 비춘다
    autoBtn.addEventListener('click', () => {
      auto = !auto;
      autoBtn.setAttribute('aria-pressed', String(auto));
      deps.store.set(AUTO_KEY, auto ? '1' : '0');
      autoState = initialState(); // 다시 켜면 처음부터 모은다(오래된 창을 버린다)
      if (!auto) { renderHint('', false); }
      drawRing();
    });
    root.querySelector('[data-act="shoot"]')!.addEventListener('click', () => void doShoot(lastQuad));

    // ── 모드 고르기: 한 쪽 | 책 두 쪽. 책 두 쪽은 찍은 펼침을 접힘에서 가른다 ──
    const modeBtns = { single: root.querySelector<HTMLButtonElement>('[data-act="mode-single"]')!, book: root.querySelector<HTMLButtonElement>('[data-act="mode-book"]')! };
    const setMode = (b: boolean) => {
      book = b;
      modeBtns.single.setAttribute('aria-pressed', String(!b));
      modeBtns.book.setAttribute('aria-pressed', String(b));
    };
    modeBtns.single.addEventListener('click', () => setMode(false));
    modeBtns.book.addEventListener('click', () => setMode(true));

    // ── 사진에서 가져오기: 골라 온 그림은 JPEG으로 줄여 쪽으로(quad 없음) ──
    async function readJpeg(f: File): Promise<Uint8Array | null> {
      try {
        const bmp = await createImageBitmap(f, { imageOrientation: 'from-image' });
        try {
          const long = Math.max(bmp.width, bmp.height);
          const k = long > 2000 ? 2000 / long : 1;
          const c = document.createElement('canvas');
          c.width = Math.max(1, Math.round(bmp.width * k));
          c.height = Math.max(1, Math.round(bmp.height * k));
          const g = c.getContext('2d')!;
          g.fillStyle = '#fff';
          g.fillRect(0, 0, c.width, c.height);
          g.drawImage(bmp, 0, 0, c.width, c.height);
          const blob = await new Promise<Blob | null>((res) => c.toBlob(res, 'image/jpeg', 0.9));
          return blob ? new Uint8Array(await blob.arrayBuffer()) : null;
        } finally {
          bmp.close();
        }
      } catch {
        return null;
      }
    }
    /** 쪽의 원근 자른 JPEG를 기본 쪽으로 삼는다. 실패하면 사진 그대로 둔다. */
    async function cropInto(pg: CapturePage) {
      if (!pg.photo) return;
      try {
        const cropped = await invoke<string>('scan_crop', { path: pg.photo, quad: pg.quad });
        if (cropped) pg.base = cropped;
      } catch { /* 자르기 실패: 사진 그대로 */ }
    }
    /** 책 두 쪽 가르기: 펼침 사진을 접힘에서 가른 왼쪽·오른쪽 경로. 못 가르거나
     * (깨진 입력은 `null`이다) 명령이 실패하면 `null` — 찍은 그대로 한 쪽으로 넣게 한다. */
    async function splitShot(path: string): Promise<[string, string] | null> {
      try {
        return (await invoke<[string, string] | null>('scan_split', { path })) ?? null;
      } catch {
        return null;
      }
    }
    async function importPhotos(files: FileList) {
      const list = [...files].filter((f) => f.type.startsWith('image/'));
      pickFile.value = '';
      if (list.length === 0) return;
      await withProgress({ title: t("사진을 읽는 중"), total: list.length }, async (p) => {
        for (const [i, f] of list.entries()) {
          const bytes = await readJpeg(f);
          // 스캔 임시 폴더에 쓸 수 있으면 찍은 쪽과 같은 길(자르기·펴기·글자 인식)로 보낸다.
          // scan_put 본문은 base64다 — Android 웹뷰는 날 바이트 본문을 넘기지 못한다(Rust `scan_put` 주석).
          const path = bytes ? await invoke<string | null>('scan_put', { b64: toBase64(bytes) }).catch(() => null) : null;
          if (bytes && path) {
            const pg: CapturePage = { base: path, photo: path, quad: null };
            pages.push(pg);
            await cropInto(pg);
            updateDone();
            setThumb(bytes);
          } else if (bytes) {
            pickedSeq += 1;
            pages.push({ base: `picked:${pickedSeq}`, photo: null, quad: null, bytes });
            updateDone();
            setThumb(bytes);
          } else {
            deps.toast(t("사진을 읽지 못했어요. 다른 사진을 골라 보세요"));
          }
          p.set(i + 1);
        }
      });
      if (pages.length > 0) noteShot(undefined);
    }
    root.querySelector('[data-act="pick"]')!.addEventListener('click', () => pickFile.click());
    pickFile.addEventListener('change', () => { if (pickFile.files) void importPhotos(pickFile.files); });

    // ── [닫기]: 찍은 장이 있으면 한 번 묻는다. 하드웨어 뒤로도 같게(__dwScanReviewBack 관례) ──
    const scrim = document.createElement('div');
    scrim.className = 'scanrv-scrim';
    scrim.hidden = true;
    const sheet = document.createElement('div');
    sheet.className = 'scanrv-sheet';
    sheet.setAttribute('role', 'dialog');
    sheet.setAttribute('aria-modal', 'true');
    sheet.hidden = true;
    sheet.innerHTML = `
      <h2 class="scanrv-sheet-title"></h2>
      <div class="scanrv-sheet-ops">
        <button type="button" data-act="discard">${t("버리기")}</button>
        <button type="button" data-act="keep">${t("계속 찍기")}</button>
      </div>`;
    root.append(scrim, sheet);
    const sheetTitle = sheet.querySelector<HTMLElement>('.scanrv-sheet-title')!;
    const openConfirm = () => {
      sheetTitle.textContent = t("찍은 {n}장을 버릴까요?", { n: pages.length });
      scrim.hidden = sheet.hidden = false;
      sheet.querySelector<HTMLButtonElement>('[data-act="keep"]')!.focus();
    };
    const closeConfirm = () => {
      if (sheet.hidden) return;
      scrim.hidden = sheet.hidden = true;
      root.focus();
    };
    const requestClose = () => (pages.length === 0 ? finish({ done: false, why: 'cancel' }, true) : openConfirm());
    closeBtn.addEventListener('click', requestClose);
    scrim.addEventListener('click', closeConfirm);
    sheet.querySelector('[data-act="discard"]')!.addEventListener('click', () => finish({ done: false, why: 'cancel' }, true));
    sheet.querySelector('[data-act="keep"]')!.addEventListener('click', closeConfirm);
    const onBack = () => {
      if (!sheet.hidden) closeConfirm();
      else requestClose();
    };

    // ── [완료]·겹썸네일: 모은 쪽을 scan.ts에 돌려준다(정리 화면이 곧 검토 흐름이다) ──
    const finishReview = () => finish({ done: true, book, pages }, true);
    doneBtn.addEventListener('click', finishReview);
    stackBtn.addEventListener('click', finishReview);

    // ── 권한 거절 화면: 미리보기 없이 뜬다(불투명 바탕) ──
    function showDenied() {
      root.innerHTML = `
        <div class="cap-denied">
          <p class="cap-denied-msg">${t("카메라를 쓰려면 권한을 켜 주세요")}</p>
          <div class="cap-denied-ops">
            <button type="button" data-act="settings">${t("설정 열기")}</button>
            <button type="button" data-act="close">${t("닫기")}</button>
          </div>
        </div>`;
      root.querySelector('[data-act="settings"]')!.addEventListener('click', () => void openAppSettings());
      root.querySelector('[data-act="close"]')!.addEventListener('click', () => finish({ done: false, why: 'cancel' }, false));
      root.focus();
    }

    // ── 열기: 권한을 묻고(처음만) 미리보기를 뒤에 깐다. unavailable은 scan.ts가 OS 스캐너로 돌린다 ──
    void (async () => {
      let opened: Awaited<ReturnType<CamSession['open']>>;
      try {
        opened = await session.open({ book });
      } catch {
        finish({ done: false, why: 'unavailable' }, false); // 다리가 예외를 던져도 OS 스캐너로 간다
        return;
      }
      if (!opened.ok) {
        if (opened.reason === 'denied') showDenied();
        else finish({ done: false, why: 'unavailable' }, false);
        return;
      }
      document.documentElement.classList.add('camera-on'); // 미리보기가 보이는 동안 페이지 바탕을 투명으로
      root.focus();
      backHook.__dwScanReviewBack = onBack;
      try {
        unframes = await session.frames(onFrame);
      } catch {
        unframes = null; // 프레임이 못 오면 수동 촬영으로만 찍는다
      }
      drawRing();
    })();
  });
}

