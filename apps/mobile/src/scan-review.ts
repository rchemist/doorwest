// 쪽 정리 화면: 촬영이 끝나면 PDF를 만들기 전에 뜨는 전체 화면. 쪽을 옮기고·빼고(되돌리기 한 칸),
// "휜 종이 펴기" 스위치를 정한다(켜면 정밀 펴기 하나뿐). 화면 번호·소리글은 지금 자리(1..N)를 따르고,
// 촬영 번호는 썸네일 짝·초점 복원의 내부 표식뿐이다.
// 하드웨어 뒤로(Android)는 [취소]와 같다(back.ts가 window.__dwScanReviewBack을 먼저 부른다, 남긴 쪽이 있으면 한 번 묻는다).
// 모델은 scan-pages.ts. 네이티브(펴기·정밀 파일)와 JPEG 읽기는 scan.ts가 의존으로 넣어 주므로
// 이 화면은 Tauri·네이티브를 모른다(시험에서 가짜를 꽂기 쉽게). [PDF 만들기]를 누르면 남긴 쪽을 돌려준다.
import './scan-review.css';
import { t, tc } from './i18n.ts';
import { withProgress } from './progress.ts';
import { openCornersEditor } from './scan-corners.ts';
import {
  dewarpCacheKey,
  initPages,
  lastRemoved,
  movePage,
  pageCount,
  removePage,
  dewarpInput,
  setDewarp,
  undoRemove,
  type ScanPage,
  type ScanPages,
} from './scan-pages.ts';
import type { DewarpMode, PreciseModelStatus } from './scan-native.ts'; // 값이 아니라 이름만(이 화면은 네이티브를 부르지 않는다)

/** 저장소: main.ts의 store와 같은 모양(설정을 기억하는 유일한 길). */
export type StoreLike = { get(k: string): string | null; set(k: string, v: string): void };

export type ScanReviewDeps = {
  /** 촬영된 JPEG 경로(촬영 순서). scan-tmp 안에 있다. */
  paths: string[];
  /** 썸네일 주소(같은 순서). scan.ts가 읽은 바이트로 만든 blob 주소다. */
  thumbUrls: string[];
  /** 마지막 "휜 종이 펴기" 선택·방식을 기억한다(main.ts가 쓰는 것과 같은 저장소). */
  store: StoreLike;
  /** 자체 촬영 쪽의 (기본 경로 → 원본 사진 경로) 짝. 원본 사진이 있는 쪽만 [모서리 고치기]를 보인다
   * (OS 스캐너·사진에서 가져온 쪽(`picked:`)은 원본이 없어 비어 있다). */
  photoByBase: Map<string, string>;
  /** 원본 사진에서 쪽 윤곽을 다시 찾는다. 못 찾으면 null. */
  detectQuad: (photo: string) => Promise<number[] | null>;
  /** 원본 사진을 네 꼭짓점으로 다시 자른 새 JPEG 경로(0.5초를 넘을 동작이라 진행 카드를 씌운다). */
  cropPhoto: (photo: string, quad: readonly number[]) => Promise<string>;
  /** 휜 종이를 편 새 JPEG 경로(언제나 정밀 펴기로 편다). 못 펴면 null(그 쪽은 원본을 쓴다). 느릴 수 있다.
   * 어느 그림을 펴는지(경로)와 가장자리 안내(framed)는 이 화면이 정한다: 모서리를 고친 쪽은 잘라 둔 쪽을
   * framed=true로 펴고, 다른 촬영 쪽은 원본 사진을 framed=false로 펴며, OS 스캐너 쪽은 framed 기본값을 따른다. */
  dewarpPage: (path: string, mode: DewarpMode, framed?: boolean) => Promise<string | null>;
  /** 정밀 펴기 파일이 받아져 있는지(있을 때의 크기는 bytes). */
  preciseModelStatus: () => Promise<PreciseModelStatus>;
  /** 정밀 펴기 파일을 받는다. 진행은 onProgress(받은 바이트, 전체 바이트), 실패·끊김은 false. */
  preciseModelDownload: (onProgress: (got: number, total: number) => void) => Promise<boolean>;
  /** scan-tmp 안 JPEG의 바이트. */
  readBytes: (path: string) => Promise<Uint8Array>;
  /** 못 받았을 때의 알림(main.ts와 같은 토스트). */
  toast: (msg: string) => void;
};

/** 돌려준 한 쪽: 원래 경로와, 펴기가 켜져 있을 때 계산해 둔 펴진 경로·바이트(못 편 쪽은 null·없음).
 * cornersFixed는 모서리 고치기로 다시 자른 쪽 표식이다 — 펴기가 잘라 둔 쪽을 framed=true로 펴야 한다. */
export type ScanReviewPage = { path: string; dewarped: string | null; jpeg?: Uint8Array; tried?: boolean; cornersFixed?: boolean };

export type ScanReviewResult =
  | { done: false } // [취소] → 스캔 전체를 버린다
  // [PDF 만들기] → 남긴 쪽(지금 순서). mode는 언제나 정밀('precise', PDF 만들기의 쪽 판정이 함께 쓴다)
  | { done: true; dewarp: boolean; mode: DewarpMode; pages: ScanReviewPage[] };

const DEWARP_KEY = 'dw.scanDewarp'; // 스위치 마지막 선택('1'·'0'). SCAN_CONSENT_KEY(dw.scanConsent)와 같은 저장소 규모
const MB = 1_000_000; // 안내 문구 "32MB"와 같은 10진 MB(파일 31.6e6바이트)

/** 펴기 계산을 캐시한다: 한 번 해 본 (쪽, 방식)짝은 다시 하지 않는다(느린 동작이므로). 방식을 바꾸면 새 방식의 키로 다시 한다. */
type DewarpCache = { tried: boolean; dewarped: string | null; jpeg?: Uint8Array; url?: string };

/** 쪽 정리 화면을 띄우고 [PDF 만들기]([취소])를 누를 때까지 기다린다. 닫으면 화면을 거둔다. */
export function openScanReview(deps: ScanReviewDeps): Promise<ScanReviewResult> {
  return new Promise((resolve) => {
    let model: ScanPages = initPages(deps.paths, deps.store.get(DEWARP_KEY) === '1');
    // 펴기 방식은 정밀 하나뿐이다. 옛 저장 값(dw.scanDewarpMode의 'basic'·'precise')은 읽지 않는다.
    const mode: DewarpMode = 'precise';
    const cache = new Map<string, DewarpCache>();
    const dewarpUrls: string[] = []; // 펴진 썸네일로 만든 것들(화면을 거둘 때 거둔다)
    // ── 모서리 고치기: 촬영 번호를 키로 원본 사진·마지막으로 적용한 사각형·다시 자른 썸네일을 기억한다.
    // 촬영 번호는 빼기 되돌리기에도 그 쪽에 붙어 다니므로(모델과 같은 표식), 다시 자른 뒤에도 짝이 유지된다. ──
    const cornerPhotos = new Map<number, string>();
    for (const pg of model.order) {
      const photo = deps.photoByBase.get(pg.path);
      if (photo) cornerPhotos.set(pg.n, photo);
    }
    const cornerQuads = new Map<number, number[]>();
    const cornerThumbs = new Map<number, string>();
    const cornerUrls: string[] = []; // 다시 자른 썸네일로 만든 것들(화면을 거둘 때 거둔다)

    const root = document.createElement("div");
    root.id = 'scan-review';
    root.className = 'scanrv';
    root.setAttribute('role', 'dialog');
    root.setAttribute('aria-modal', 'true');
    root.setAttribute('aria-label', t("쪽 정리"));
    root.tabIndex = -1;
    root.innerHTML = `
      <header class="scanrv-bar">
        <button type="button" class="scanrv-cancel" data-act="cancel">${t("취소")}</button>
        <span class="scanrv-title">${t("쪽 정리")}</span>
        <button type="button" class="scanrv-make" data-act="make">${t("PDF 만들기")}</button>
      </header>
      <div class="scanrv-scroll"><div class="scanrv-grid" role="list"></div></div>
      <footer class="scanrv-foot">
        <div class="scanrv-undobar" role="status" hidden>
          <span class="scanrv-undo-msg"></span>
          <button type="button" class="scanrv-undo-btn" data-act="undo">${t("되돌리기")}</button>
        </div>
        <label class="scanrv-switch">
          <span>${t("휜 종이 펴기")}</span>
          <input type="checkbox" class="scanrv-switch-box" />
        </label>
        <p class="scanrv-help">${t("켜면 휘어진 종이를 평평하게 펴요. 이상하면 끄세요.")}</p>
      </footer>`;
    document.body.appendChild(root);

    const grid = root.querySelector<HTMLElement>('.scanrv-grid')!;
    const makeBtn = root.querySelector<HTMLButtonElement>('[data-act="make"]')!;
    const undoBar = root.querySelector<HTMLElement>('.scanrv-undobar')!;
    const undoMsg = root.querySelector<HTMLElement>('.scanrv-undo-msg')!;
    const switchBox = root.querySelector<HTMLInputElement>('.scanrv-switch-box')!;
    switchBox.checked = model.dewarp;

    // ── 그리기: 쪽 목록이 바뀔 때마다 그리드만 다시 그린다(스위치·안내는 그대로 둔다) ──
    // 다시 그린 뒤 누르던 단추로 초점을 되돌린다(옮기기·빼기를 이어 하기 쉽게).
    let focusKeep: { act: string; n: number } | null = null;
    function thumbOf(pg: ScanPage): string {
      const c = cache.get(dewarpCacheKey(pg.path)); // 정밀로 편 모습만 쓴다
      if (model.dewarp && c?.url) return c.url;
      return cornerThumbs.get(pg.n) ?? deps.thumbUrls[pg.n - 1]; // 다시 자른 모습이 있으면 그것부터
    }
    function render() {
      const active = document.activeElement;
      if (active instanceof HTMLElement && active.matches('.scanrv-cell button')) {
        const n = (active.closest(".scanrv-cell") as HTMLElement | null)?.dataset.n; // 촬영 번호(표식)로 찾는다 — 화면 번호는 자리가 바뀌면 달라진다
        const act = (active as HTMLButtonElement).dataset.act;
        if (n && act) focusKeep = { act, n: Number(n) };
      } else focusKeep = null;
      grid.replaceChildren(...model.order.map((pg, i) => cellEl(pg, i)));
      makeBtn.disabled = pageCount(model) === 0;
      if (focusKeep) {
        const btn = [...grid.querySelectorAll<HTMLButtonElement>('button')].find(
          (b) => b.dataset.act === focusKeep!.act && (b.closest(".scanrv-cell") as HTMLElement | null)?.dataset.n === String(focusKeep!.n),
        );
        btn?.focus();
        focusKeep = null;
      }
    }
    function cellEl(pg: ScanPage, i: number): HTMLElement {
      const pos = i + 1; // 지금 자리(1..N): 화면 번호·소리글은 자리를 따른다. 촬영 번호(pg.n)는 내부 표식뿐이다
      const cell = document.createElement("div");
      cell.className = 'scanrv-cell';
      cell.dataset.n = String(pg.n); // 촬영 번호 표식(초점 복원·썸네일 짝에 쓴다)
      cell.setAttribute('role', 'listitem');
      cell.setAttribute('aria-label', t("{n}쪽", { n: pos }));
      cell.innerHTML = `
        <img class="scanrv-thumb" alt="" src="${thumbOf(pg)}" />
        <span class="scanrv-num" aria-hidden="true">${pos}</span>
        <div class="scanrv-ops">
          <div class="scanrv-move">
          <button type="button" data-act="earlier" aria-label="${t("{n}쪽 앞으로", { n: pos })}"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 18l-6-6 6-6"/></svg><span>${tc("쪽 옮기기", "앞으로")}</span></button>
          <button type="button" data-act="later" aria-label="${t("{n}쪽 뒤로", { n: pos })}"><span>${tc("쪽 옮기기", "뒤로")}</span><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 6l6 6-6 6"/></svg></button>
          </div>
          ${cornerPhotos.has(pg.n) ? `<button type="button" data-act="corners" aria-label="${t("{n}쪽 모서리 고치기", { n: pos })}"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 9V6a2 2 0 0 1 2-2h3"/><path d="M15 4h3a2 2 0 0 1 2 2v3"/><path d="M20 15v3a2 2 0 0 1-2 2h-3"/><path d="M9 20H6a2 2 0 0 1-2-2v-3"/></svg><span>${t("모서리 고치기")}</span></button>` : ''}
          <button type="button" data-act="remove" aria-label="${t("{n}쪽 빼기", { n: pos })}">${t("빼기")}</button>
        </div>`;
      const earlier = cell.querySelector<HTMLButtonElement>('[data-act="earlier"]')!;
      const later = cell.querySelector<HTMLButtonElement>('[data-act="later"]')!;
      earlier.disabled = i === 0;
      later.disabled = i === model.order.length - 1;
      earlier.addEventListener('click', () => act((s) => movePage(s, i, -1)));
      later.addEventListener('click', () => act((s) => movePage(s, i, 1)));
      cell.querySelector('[data-act="remove"]')!.addEventListener('click', () => act((s) => removePage(s, i), true));
      cell.querySelector('[data-act="corners"]')?.addEventListener('click', () => void fixCorners(pg.n));
      return cell;
    }
    // ── [모서리 고치기]: 원본 사진 네 꼭짓점을 끌어 맞춰 다시 자른다. 적용하면 이 쪽의 펴기 계산을
    // 버려 다시 하게 하고(캐시는 경로가 키라, 경로가 같아도 지운다), 펴기 원도 잘라 둔 쪽으로 바꾼다 —
    // 사용자가 쪽 가장자리를 직접 맞췄으므로 더는 원본 사진을 펴지 않는다. ──
    async function fixCorners(n: number) {
      const photo = cornerPhotos.get(n);
      if (!photo) return;
      const r = await openCornersEditor({
        photo,
        initialQuad: cornerQuads.get(n) ?? null,
        detect: () => deps.detectQuad(photo),
        crop: (q) => deps.cropPhoto(photo, q),
        readBytes: deps.readBytes,
        toast: deps.toast,
      });
      if (!r.done) return;
      cornerQuads.set(n, [...r.quad]);
      const pg = model.order.find((p) => p.n === n);
      if (!pg) return; // 편집기 동안 목록이 바뀌었으면(일어날 일 없다) 조용히 둔다
      cache.delete(dewarpCacheKey(pg.path));
      let thumb = cornerThumbs.get(n);
      if (thumb) URL.revokeObjectURL(thumb);
      try {
        const jpeg = await deps.readBytes(r.path);
        thumb = URL.createObjectURL(new Blob([jpeg as BlobPart], { type: 'image/jpeg' }));
        cornerUrls.push(thumb);
        cornerThumbs.set(n, thumb);
      } catch { /* 새 쪽을 못 읽어도 경로는 바꾼다(썸네일은 이전 모습을 둔다) */ }
      model = { ...model, order: model.order.map((p) => (p.n === n ? { ...p, path: r.path } : p)) };
      render();
      grid.querySelector<HTMLButtonElement>(`.scanrv-cell[data-n="${n}"] [data-act="corners"]`)?.focus();
      if (model.dewarp) void dewarpAll(); // 스위치가 켜져 있으면 곧바로 다시 편다
    }
    /** 모델을 바꾸고 다시 그린다. undoBar는 빼기·되돌리기 때만 알린다. */
    function act(change: (s: ScanPages) => ScanPages | null, removed = false) {
      const next = change(model);
      if (!next) return;
      model = next;
      render();
      if (removed) {
        const last = lastRemoved(model);
        undoMsg.textContent = t("{n}쪽을 뺐어요", { n: last!.at + 1 }); // 뺐을 때의 자리(지금 화면 번호). 촬영 번호가 아니다
        undoBar.hidden = false;
        // 초점: 빼기 단추가 사라졌으므로 다음 쪽의 [빼기]로(이어 빼기 쉽게), 뺀 쪽이 마지막이었으면 [되돌리기]로
        const nextPg = model.order[last!.at];
        const nextBtn = nextPg ? grid.querySelector<HTMLButtonElement>(`.scanrv-cell[data-n="${nextPg.n}"] [data-act="remove"]`) : null;
        (nextBtn ?? undoBar.querySelector<HTMLButtonElement>('.scanrv-undo-btn')!).focus();
      }
      // 옮기기 때는 되돌리기 알림을 그대로 둔다
    }
    undoBar.querySelector('.scanrv-undo-btn')!.addEventListener('click', () => {
      const next = undoRemove(model);
      if (!next) return;
      model = next;
      undoBar.hidden = true;
      render();
    });

    // ── 휜 종이 펴기: 켜면 남긴 쪽을 정밀 펴기로 순서대로 펴고(진행 카드, 느릴 수 있다) 썸네일을 펴진 모습으로 바꾼다.
    // 못 편 쪽은 원본 그대로다(조용히). 끄면 원래 썸네일로 돌아온다. 계산은 쪽마다 캐시해 다시 켜도 다시 펴지 않는다. ──
    async function dewarpAll() {
      const fresh = model.order.filter((pg) => !cache.get(dewarpCacheKey(pg.path))?.tried);
      if (fresh.length === 0) {
        render();
        return;
      }
      await withProgress({ title: t("종이를 펴는 중"), total: model.order.length }, async (p) => {
        let done = 0;
        for (const pg of model.order) {
          const key = dewarpCacheKey(pg.path);
          let c = cache.get(key);
          if (!c) cache.set(key, (c = { tried: false, dewarped: null }));
          if (!c.tried) {
            c.tried = true;
            try {
              // 어느 그림을 무엇으로 펴는지는 순수 모델의 규칙 그대로다(scan-pages.ts dewarpInput).
              const src = dewarpInput(mode, cornerQuads.has(pg.n), pg.path, deps.photoByBase);
              const flat = await deps.dewarpPage(src.path, mode, src.framed);
              if (flat) {
                const jpeg = await deps.readBytes(flat);
                c.dewarped = flat;
                c.jpeg = jpeg;
                c.url = URL.createObjectURL(new Blob([jpeg as BlobPart], { type: 'image/jpeg' }));
                dewarpUrls.push(c.url);
              }
            } catch {
              c.dewarped = null; // 펴기·읽기가 실패한 쪽은 원본을 쓴다
            }
          }
          p.set(++done);
        }
      });
      render();
    }

    /** 스위치를 끈다(기억도 끔): 받기 시트 닫기·받기 실패·파일 없음 때와 직접 끄기의 공통 길. */
    function turnOff() {
      model = setDewarp(model, false);
      deps.store.set(DEWARP_KEY, '0');
      switchBox.checked = false;
      render();
    }
    /** 스위치를 켜면: 정밀 펴기 파일이 있으면 바로 펴고, 없으면 받기 시트를 보인다. */
    async function turnOn() {
      let installed = false;
      try {
        installed = (await deps.preciseModelStatus()).installed;
      } catch { /* 못 알아내면 없는 것으로 본다(scan-native와 같은 규칙) */ }
      if (installed) void dewarpAll();
      else openDlSheet();
    }
    /** 열 때: 켜짐이 기억돼 있어도 정밀 펴기 파일이 없으면 끈 채로 연다(받기 시트는 자동으로 띄우지 않는다). */
    async function initDewarp() {
      if (!model.dewarp) return;
      let installed = false;
      try {
        installed = (await deps.preciseModelStatus()).installed;
      } catch { /* 못 알아내면 없는 것으로 본다 */ }
      if (!installed) {
        turnOff(); // 파일이 지워졌으면 조용히 끈다(기억도 끔)
        return;
      }
      void dewarpAll(); // 켜짐이 기억된 스캔은 열자마자 편다
    }

    // ── 받기 시트: 스위치를 켰는데 정밀 펴기 파일이 없을 때. [받기]·[취소]. ──
    const dlScrim = document.createElement("div");
    dlScrim.className = 'scanrv-scrim';
    dlScrim.hidden = true;
    const dlSheet = document.createElement("div");
    dlSheet.className = 'scanrv-sheet scanrv-dl'; // scanrv-dl: 받기 시트 표식(버림 묻기와 같은 시트 모양, 시험은 이 표식으로 가린다)
    dlSheet.setAttribute('role', 'dialog');
    dlSheet.setAttribute('aria-modal', 'true');
    dlSheet.setAttribute('aria-label', t("정밀 펴기를 쓰려면 파일을 한 번 받아야 해요"));
    dlSheet.hidden = true;
    dlSheet.innerHTML = `
      <h2>${t("정밀 펴기를 쓰려면 파일을 한 번 받아야 해요")}</h2>
      <div class="scanrv-sheet-body">
        <p>${t("크기는 32MB예요. 와이파이에서 받으면 데이터 걱정이 없어요.")}</p>
        <p>${t("받은 뒤에는 인터넷 없이 이 폰 안에서만 펴요. 찍은 종이는 어디로도 보내지 않아요.")}</p>
      </div>
      <div class="scanrv-sheet-ops">
        <button type="button" data-act="get">${t("받기")}</button>
        <button type="button" data-act="cancel">${t("취소")}</button>
      </div>`;
    root.append(dlScrim, dlSheet);
    const openDlSheet = () => {
      dlScrim.hidden = dlSheet.hidden = false;
      dlSheet.querySelector<HTMLButtonElement>('[data-act="cancel"]')!.focus(); // 엔터가 받기를 시작하지 않게 안전한 쪽에 초점
    };
    const closeDlSheet = () => {
      if (dlSheet.hidden) return;
      dlScrim.hidden = dlSheet.hidden = true;
      switchBox.focus();
    };
    dlScrim.addEventListener('click', () => { closeDlSheet(); turnOff(); }); // 닫으면 스위치를 끈다
    dlSheet.querySelector('[data-act="cancel"]')!.addEventListener('click', () => { closeDlSheet(); turnOff(); });
    dlSheet.querySelector('[data-act="get"]')!.addEventListener('click', () => {
      closeDlSheet();
      void downloadPrecise();
    });
    /** 정밀 펴기 파일을 받는다(진행 카드 "n / 32MB"). 받으면 남긴 쪽을 정밀로 편다,
     * 못 받으면 알리고 스위치를 끈다. */
    async function downloadPrecise() {
      const ok = await withProgress(
        { title: t("정밀 펴기 파일을 받는 중"), unit: 'MB', total: 32 },
        (p) => deps.preciseModelDownload((got, total) => {
          const totalMb = Math.round(total / MB);
          p.set(Math.floor(got / MB), totalMb > 0 ? totalMb : undefined); // 한 묶음 단위(1MB)로 보인다
        }),
      );
      if (ok === true) {
        void dewarpAll();
        switchBox.focus();
      } else {
        deps.toast(t("받지 못했어요. 인터넷 연결을 확인하고 다시 해 주세요."));
        turnOff();
        switchBox.focus();
      }
    }

    switchBox.addEventListener('change', () => {
      if (!switchBox.checked) { turnOff(); return; }
      model = setDewarp(model, true);
      deps.store.set(DEWARP_KEY, '1');
      void turnOn();
    });
    void initDewarp(); // 켜짐이 기억된 스캔은 파일이 있을 때만 열자마자 편다

    // ── [취소]: 스캔 전체를 버린다. 남긴 쪽이 있으면 한 번 묻는다.
    // 하드웨어 뒤로(Android)도 같게: back.ts가 화면이 열려 있는 동안 onBack을 부른다. ──
    const scrim = document.createElement("div");
    scrim.className = 'scanrv-scrim';
    scrim.hidden = true;
    const sheet = document.createElement("div");
    sheet.className = 'scanrv-sheet';
    sheet.setAttribute('role', 'dialog');
    sheet.setAttribute('aria-modal', 'true');
    sheet.hidden = true;
    sheet.innerHTML = `
      <h2 class="scanrv-sheet-title"></h2>
      <div class="scanrv-sheet-ops">
        <button type="button" data-act="discard">${t("버리기")}</button>
        <button type="button" data-act="keep">${t("계속 정리")}</button>
      </div>`;
    root.append(scrim, sheet);
    const sheetTitle = sheet.querySelector<HTMLElement>('.scanrv-sheet-title')!;
    const openConfirm = () => {
      sheetTitle.textContent = t("스캔한 {n}쪽을 버릴까요?", { n: pageCount(model) });
      scrim.hidden = sheet.hidden = false;
      sheet.querySelector<HTMLButtonElement>('[data-act="keep"]')!.focus();
    };
    const closeConfirm = () => {
      if (sheet.hidden) return;
      scrim.hidden = sheet.hidden = true;
      root.focus();
    };
    root.querySelector('.scanrv-cancel')!.addEventListener('click', () => {
      if (pageCount(model) === 0) finish({ done: false });
      else openConfirm();
    });
    scrim.addEventListener('click', closeConfirm);
    sheet.querySelector('[data-act="discard"]')!.addEventListener('click', () => finish({ done: false }));
    sheet.querySelector('[data-act="keep"]')!.addEventListener('click', closeConfirm);

    // ── [PDF 만들기]: 남긴 쪽(지금 순서)과 펴기 계산을 scan.ts에 돌려준다(방식은 언제나 정밀) ──
    makeBtn.addEventListener('click', () => {
      undoBar.hidden = true;
      finish({
        done: true,
        dewarp: model.dewarp,
        mode, // PDF 만들기의 쪽 판정(keepFlat)이 정밀로 편 쪽을 다룬다
        pages: model.order.map((pg) => {
          const c = cache.get(dewarpCacheKey(pg.path));
          return { path: pg.path, dewarped: c?.dewarped ?? null, jpeg: c?.jpeg, tried: c?.tried ?? false, cornersFixed: cornerQuads.has(pg.n) };
        }),
      });
    });

    // ── 하드웨어 뒤로(Android, back.ts → __dwScanReviewBack): 받기 시트·묻기가 떠 있으면 닫고, 아니면 [취소]와 같다. ──
    const backHook = window as unknown as { __dwScanReviewBack?: () => void };
    const onBack = () => {
      if (!dlSheet.hidden) { dlScrim.hidden = dlSheet.hidden = true; turnOff(); }
      else if (!sheet.hidden) closeConfirm();
      else if (pageCount(model) === 0) finish({ done: false });
      else openConfirm();
    };

    function finish(result: ScanReviewResult) {
      if (backHook.__dwScanReviewBack === onBack) delete backHook.__dwScanReviewBack;
      for (const u of dewarpUrls) URL.revokeObjectURL(u);
      for (const u of cornerUrls) URL.revokeObjectURL(u);
      root.remove();
      resolve(result);
    }

    render();
    root.focus();
    backHook.__dwScanReviewBack = onBack;
  });
}
