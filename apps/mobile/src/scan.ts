// 종이 스캔: 자체 촬영 화면(capture-screen.ts)으로 카메라를 먼저 시도하고,
// 카메라를 못 쓰는 기기만 기존 OS 스캐너(iOS VisionKit·Rust scan_document, Android ML Kit·ScanBridge.kt)로 간다.
// 찍은 쪽은 쪽 정리 화면(scan-review.ts)에서 순서와 "휜 종이 펴기"를 정한 뒤 한 PDF로 만든다
// (scan-pdf.ts: 쪽 그림 + scan-native.ts ocrPage의 보이지 않는 글자 층).
// 정밀 펴기는 모서리를 자동으로 잡은 자체 촬영 쪽의 원본 사진을 편다(framed=false); 모서리를 고친 쪽과 OS 스캐너
// 쪽은 잘린 사진(framed 기본 true)을 편다.
// iOS는 기기 안에서 처리하고, Android는 Google Play 서비스가 처리한다(처음 쓸 때 안내·동의는 main.ts).
import { invoke } from '@tauri-apps/api/core';
import { t } from './i18n.ts';
import { withProgress } from './progress.ts';
import { jpegsToPdf, scanName, type ScanPdfPage } from './scan-pdf.ts';
import {
  ocrPage as ocrPageNative,
  dewarpPage as dewarpPageNative,
  preciseModelStatus as preciseModelStatusNative,
  preciseModelDownload as preciseModelDownloadNative,
  preciseModelDelete as preciseModelDeleteNative,
  type DewarpMode,
  type OcrLine,
  type PreciseModelStatus,
} from './scan-native.ts';
import { dewarpInput, keepFlat } from './scan-pages.ts';
import { openScanReview, type ScanReviewResult, type StoreLike } from './scan-review.ts';
import { openCaptureScreen } from './capture-screen.ts';

type ScanResult = { supported: boolean; paths: string[] };

/** 이 기기가 iOS인지. (iPadOS의 "데스크톱 웹사이트" 모드는 Macintosh로 보이지만 터치가 있다.) */
export const isIos = (): boolean =>
  /iPhone|iPad|iPod/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

type DoorWestScan = { start(): boolean };
const androidBridge = (): DoorWestScan | undefined => (window as unknown as { DoorWestScan?: DoorWestScan }).DoorWestScan;

/** Android(ML Kit 문서 스캐너, ScanBridge.kt)인지. */
export const isAndroidScan = (): boolean => !!androidBridge();

/** 스캔 행을 보일 플랫폼인지: iOS(VisionKit)·Android(ML Kit). */
export const scanAvailable = (): boolean => isIos() || isAndroidScan();

/** Android 스캐너를 띄우고 결과(window.__dwScanDone)를 기다린다. 다리가 이미 쓰는 중이면 취소처럼 돌려준다. */
function androidScan(): Promise<ScanResult> {
  return new Promise((resolve) => {
    const w = window as unknown as { __dwScanDone?: (r: ScanResult) => void };
    w.__dwScanDone = (r) => { delete w.__dwScanDone; resolve(r); };
    if (!androidBridge()!.start()) { delete w.__dwScanDone; resolve({ supported: true, paths: [] }); }
  });
}

type ScanNative = {
  ocrPage(path: string): Promise<OcrLine[]>;
  dewarpPage(path: string, mode?: DewarpMode, framed?: boolean): Promise<string | null>;
  preciseModelStatus(): Promise<PreciseModelStatus>;
  preciseModelDownload(onProgress: (got: number, total: number) => void): Promise<boolean>;
  preciseModelDelete(): Promise<void>;
};
/** e2e 시험이 네이티브 대신 가짜를 꽂는 길(window.DoorWestScan·DoorWestCalendar 다리와 같은 창 문풀). */
const scanNative = (): ScanNative =>
  (window as unknown as { __dwScanNative?: ScanNative }).__dwScanNative ?? {
    ocrPage: ocrPageNative,
    dewarpPage: dewarpPageNative,
    preciseModelStatus: preciseModelStatusNative,
    preciseModelDownload: preciseModelDownloadNative,
    preciseModelDelete: preciseModelDeleteNative,
  };

/** 설정 시트(main.ts)의 "정밀 펴기 파일 지우기" 행이 쓰는 상태·지우기. 창 문풀(window.__dwScanNative)이 있으면 그쪽을 따른다. */
export const preciseModelStatus = (): Promise<PreciseModelStatus> => scanNative().preciseModelStatus();
export const preciseModelDelete = (): Promise<void> => scanNative().preciseModelDelete();

/** scan-tmp 안 JPEG의 바이트. */
const readScanJpeg = async (path: string): Promise<Uint8Array> => new Uint8Array(await invoke<ArrayBuffer>('scan_read', { path }));

/** 저장소 접근이 막힌 환경에서도 기본값으로 동작한다(main.ts의 store와 같은 모양). */
const localStore: StoreLike = {
  get: (k) => { try { return localStorage.getItem(k); } catch { return null; } },
  set: (k, v) => { try { localStorage.setItem(k, v); } catch { /* 기억만 못 한다 */ } },
};

/**
 * 문서 카메라를 띄워 종이를 찍고, 쪽 정리 화면을 거쳐 PDF 바이트를 만든다. 취소·실패면 null(실패는 토스트).
 * 자체 카메라를 못 쓰는 기기(시뮬레이터 등)는 OS 스캐너로 간다. 임시 JPEG는 이 흐름이 끝날 때 항상 지운다.
 */
export async function scanPaperToPdf(toast: (msg: string) => void, store: StoreLike = localStore): Promise<{ name: string; bytes: Uint8Array } | null> {
  try {
    // 자체 촬영을 먼저 시도한다. unavailable만 OS 스캐너 대체 경로로 간다.
    const cap = await openCaptureScreen({ store, toast });
    if (cap.done) {
      // 쪽 바이트: 카메라 쪽은 잘라 둔 JPEG(scan_read), 사진에서 가져온 쪽은 이미 들고 있는 바이트.
      const read = await withProgress({ title: t("스캔한 종이를 정리하는 중"), total: cap.pages.length }, async (p) => {
        const paths: string[] = [];
        const bytes: Uint8Array[] = [];
        for (const pg of cap.pages) {
          paths.push(pg.base);
          bytes.push(pg.bytes ?? await readScanJpeg(pg.base));
          p.set(bytes.length);
        }
        return { paths, bytes };
      });
      if (!read) return null;
      // 펴기가 원본 사진을 펴는 쪽의 짝. 스캔 임시 폴더에 못 쓴 가져온 사진(picked:)만 원본이 없다.
      const photoByBase = new Map<string, string>();
      for (const pg of cap.pages) if (pg.photo) photoByBase.set(pg.base, pg.photo); // 못 자른 쪽(base = 사진)도 원본 사진 기준으로 편다
      return await reviewAndBuild(read, photoByBase, toast, store);
    }
    if (cap.why !== 'unavailable') return null; // 취소·권한 화면에서 닫기: 조용히 돌아간다

    // ── OS 스캐너 대체 경로(기존 흐름 그대로): 카메라 → 쪽 JPEG 읽기. 0.5초를 넘을 동작이므로 진행 카드로 씌운다(쪽마다 n/N). ──
    const read = await withProgress({ title: t("스캔한 종이를 정리하는 중") }, async (p) => {
      const r = await (isAndroidScan() ? androidScan() : invoke<ScanResult>('scan_document'));
      if (!r.supported) {
        toast(t("이 기기에서는 스캔을 쓸 수 없어요"));
        return null;
      }
      if (r.paths.length === 0) return null; // 취소·실패: 조용히 돌아간다
      const bytes: Uint8Array[] = [];
      p.set(0, r.paths.length);
      for (const path of r.paths) {
        bytes.push(await readScanJpeg(path));
        p.set(bytes.length);
      }
      return { paths: r.paths, bytes };
    });
    if (!read) return null;
    return await reviewAndBuild(read, new Map(), toast, store);
  } catch (err) {
    console.error('scan failed', err);
    toast(t("스캔을 PDF로 만들지 못했어요"));
    return null;
  } finally {
    // 임시 JPEG는 카메라가 돌려준 뒤 어느 길로 끝나도(읽기 실패·예외·취소·완료) 한 곳에서 지운다.
    void invoke('scan_clean').catch(() => {});
  }
}

/**
 * 쪽 정리 화면을 거쳐 PDF를 만든다: 취소하면 스캔 전체를 버리고(한 번 묻는 것은 화면이 맡는다),
 * [PDF 만들기]면 남긴 쪽 순서대로 펴진 그림과 인식한 글 줄을 모아 한 PDF로 만든다. 카드는 "글자 읽는 중 n/N".
 * photoByBase는 자체 촬영 쪽의 (기본 경로 → 원본 사진 경로) 짝이다. 이 쪽은 펴기가 원본 사진을 펴고(framed=false),
 * OS 스캐너 쪽은 잘린 사진(framed 기본 true)을 편다. 쪽 판정: 펴기가 켜져 있고 편 쪽이 있을 때만,
 * 편 쪽의 글자가 눈에 띄게 줄었는지 본다(원본 읽기는 그때만).
 */
async function reviewAndBuild(
  read: { paths: string[]; bytes: Uint8Array[] },
  photoByBase: Map<string, string>,
  toast: (msg: string) => void,
  store: StoreLike,
): Promise<{ name: string; bytes: Uint8Array } | null> {
  const origBytes = new Map(read.paths.map((path, i) => [path, read.bytes[i]]));
  {
    const thumbs = read.bytes.map((b) => URL.createObjectURL(new Blob([b as BlobPart], { type: 'image/jpeg' })));
    let result: ScanReviewResult;
    try {
      result = await openScanReview({
        paths: read.paths,
        thumbUrls: thumbs,
        store,
        photoByBase,
        // 모서리 고치기: 원본 사진에서 윤곽을 다시 찾고(scan_detect), 네 꼭짓점으로 다시 자른다
        // (scan_crop, 0.5초를 넘을 동작이라 진행 카드를 씌운다). 못 찾으면 편집기가 안쪽 5%로 시작한다.
        detectQuad: (photo) => invoke<number[] | null>('scan_detect', { path: photo }).catch(() => null),
        cropPhoto: (photo, quad) =>
          withProgress({ title: t("모서리를 다시 자르는 중"), delay: 500 }, () =>
            invoke<string>('scan_crop', { path: photo, quad: [...quad] })),
        // 어느 그림을 펴는지(원본 사진·잘린 쪽)와 framed는 쪽 정리 화면이 정해서 넘긴다(모서리 고치기 짝).
        dewarpPage: (path, mode, framed) => scanNative().dewarpPage(path, mode, framed),
        preciseModelStatus: () => scanNative().preciseModelStatus(),
        preciseModelDownload: (onProgress) => scanNative().preciseModelDownload(onProgress),
        readBytes: async (path) => origBytes.get(path) ?? readScanJpeg(path),
        toast,
      });
    } finally {
      for (const u of thumbs) URL.revokeObjectURL(u); // 썸네일은 화면이 닫히면 필요 없다
    }
    if (!result.done) return null;

    const pages: ScanPdfPage[] = [];
    await withProgress({ title: t("글자 읽는 중"), total: result.pages.length }, async (p) => {
      for (const [i, pg] of result.pages.entries()) {
        let finalPath = pg.path;
        // 못 편 쪽은 원본. 정리 화면이 이미 이 (쪽, 방식)짝을 해 보고 못 폈으면(tried) 한 번 더 하지 않는다.
        // 어느 그림을 무엇으로 펴는지는 쪽 정리 화면과 같은 규칙이다(scan-pages.ts dewarpInput).
        const src = dewarpInput(result.mode, !!pg.cornersFixed, pg.path, photoByBase);
        if (result.dewarp) finalPath = pg.dewarped ?? (pg.tried ? null : await scanNative().dewarpPage(src.path, result.mode, src.framed)) ?? pg.path;
        let lines: OcrLine[];
        if (result.dewarp && finalPath !== pg.path) {
          const flatLines = await scanNative().ocrPage(finalPath);
          const origLines = await scanNative().ocrPage(pg.path);
          if (keepFlat(flatLines, origLines)) lines = flatLines;
          else { finalPath = pg.path; lines = origLines; } // 펴서 글자를 잃었으면 원본 쪽·원본 글줄을 쓴다
        } else {
          lines = await scanNative().ocrPage(finalPath); // 못 읽은 쪽은 그림만
        }
        // 모서리를 고친 쪽은 잘라 둔 경로라 처음 읽은 바이트(origBytes)에 없다 — 그때는 새로 읽는다.
        const jpeg = finalPath === pg.path ? (origBytes.get(pg.path) ?? (await readScanJpeg(pg.path))) : (pg.jpeg ?? (await readScanJpeg(finalPath)));
        pages.push({ jpeg, lines });
        p.set(i + 1);
      }
    });
    return { name: scanName(new Date()), bytes: await jpegsToPdf(pages) };
  }
}
