// 홈 카드의 첫 쪽 그림: 문서를 열 때와 저장한 뒤에 1쪽을 작은 PNG로 떠서 앱 데이터 폴더에
// 문서 아이디로 둔다(src-tauri/src/home.rs). 뒤에서 돌고, 실패해도 조용히 넘어간다 —
// 열기·저장을 막는 일이 없다. 호출한 쪽이 탭이 아직 열려 있는지 `alive`로 알려 준다.
import { invoke } from '@tauri-apps/api/core';

import type { DocEditor } from './editors';
import { HwpEditor } from './hwp-editor';
import { pageSvgStudio } from './hwp-sdk';
import { OfficeEditor } from './office-editor';
import { PdfEditor } from './pdf/pdf-editor';

/** 그림 폭(px). 가장 큰 쓰임(이어서 하기 카드 188px)의 2배쯤. */
const WIDTH = 400;

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('image'));
    img.src = src;
  });
}

/** 이미지를 폭 WIDTH(원본이 더 작으면 그대로)의 흰 바탕 PNG(base64)로. */
async function shrink(img: HTMLImageElement): Promise<string | null> {
  const w = img.naturalWidth || img.width;
  const h = img.naturalHeight || img.height;
  if (!w || !h) return null;
  const scale = Math.min(1, WIDTH / w);
  const canvas = document.createElement('canvas');
  canvas.width = Math.max(1, Math.round(w * scale));
  canvas.height = Math.max(1, Math.round(h * scale));
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL('image/png').split(',')[1] ?? null;
}

/** 편집기의 1쪽 PNG(base64). 그릴 수 없는 형식·상태면 null. */
export async function firstPagePng(editor: DocEditor): Promise<string | null> {
  if (editor instanceof HwpEditor) {
    const studio = editor.studioInstance;
    if (!studio) return null;
    const svg = await pageSvgStudio(studio, 0);
    if (!svg) return null;
    const url = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
    return shrink(await loadImage(url));
  }
  if (editor instanceof PdfEditor) return editor.renderPng(0, WIDTH);
  if (editor instanceof OfficeEditor) {
    const { png } = await editor.renderPage(1);
    return shrink(await loadImage(`data:image/png;base64,${png}`));
  }
  return null;
}

/** 1쪽을 떠서 `id`의 그림으로 둔다. `alive`가 false가 되면(탭을 닫음) 쓰지 않고 멈춘다. */
export async function saveFirstPage(id: string, editor: DocEditor, alive: () => boolean): Promise<boolean> {
  try {
    if (editor instanceof HwpEditor) await editor.whenLoaded();
    if (!alive()) return false;
    // 암호 문서는 첫 쪽 그림 대신 자물쇠를 둔다(앞서 남긴 그림은 덮인다).
    if (editor.sealed) {
      await invoke('home_thumb_lock', { id });
      return true;
    }
    const b64 = await firstPagePng(editor);
    if (!b64 || !alive()) return false;
    await invoke('home_thumb_save', { id, b64 });
    return true;
  } catch {
    return false;
  }
}
