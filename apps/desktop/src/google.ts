// 구글 문서·시트·슬라이드를 열고 올린다. 로그인·고르기는 시스템 브라우저, 통신은 src-tauri/src/google.rs.
// 연 문서는 경로 없는 새 문서이고, 어느 구글 문서에서 왔는지만 탭과 함께 기억한다.
import { invoke } from '@tauri-apps/api/core';

import { chooseDialog, confirmDialog, notice } from './dialog';
import { t, tx } from './i18n';
import { toBase64, type DocRecord } from './store';

/** google.rs의 Linked. */
export interface Linked {
  id: string;
  name: string;
  format: 'docx' | 'xlsx' | 'pptx';
  /** 마지막으로 바뀐 때. 덮어쓰기 전에 그대로인지 본다. */
  stamp: string;
  canEdit: boolean;
}

const ERRORS: Record<string, string> = {
  network: '인터넷에 연결하지 못했습니다',
  too_large: '구글이 한 번에 내보내 주는 크기(10MB)를 넘는 문서라 열 수 없습니다',
  drive_full: '구글 드라이브에 남은 공간이 없습니다',
  busy: '구글 서버가 붐빕니다. 잠시 뒤에 다시 해 주세요',
  denied: '이 구글 문서를 다룰 권한이 없습니다',
  not_found: '구글 드라이브에서 문서를 찾을 수 없습니다',
  unsupported: '구글 문서, 시트, 슬라이드만 열 수 있습니다',
};
export const googleError = (code: unknown): string => t(ERRORS[String(code)] ?? '구글과 주고받지 못했습니다');

const links = new Map<string, Linked>();
export const linkOf = (docId: string): Linked | null => links.get(docId) ?? null;
export const forgetLink = (docId: string): void => void links.delete(docId);
export const canUpload = (kind: DocRecord['kind']): kind is Linked['format'] =>
  kind === 'docx' || kind === 'xlsx' || kind === 'pptx';

let ready = false;
/** 이 빌드에 구글 연동이 들었는지. 없으면 메뉴와 단추를 두지 않는다. */
export const googleReady = (): boolean => ready;
export async function checkGoogle(): Promise<boolean> {
  ready = await invoke<boolean>('google_ready').catch(() => false);
  return ready;
}

/** 브라우저에서 마칠 때까지 기다리는 창. 취소하면 null. */
async function inBrowser(pick: boolean): Promise<string[] | null> {
  const backdrop = document.createElement('div');
  backdrop.className = 'dialog-backdrop';
  const box = document.createElement('div');
  box.className = 'dialog';
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  const title = document.createElement('div');
  title.className = 'dialog-title';
  title.textContent = pick ? t('브라우저에서 구글 문서를 고르세요') : t('브라우저에서 구글에 로그인하세요');
  const message = document.createElement('div');
  message.className = 'dialog-message';
  message.textContent = t('앱은 고른 파일과 앱이 올린 파일만 다룰 수 있고, 드라이브의 다른 파일은 보지 못합니다.');
  const row = document.createElement('div');
  row.className = 'dialog-buttons';
  const cancel = document.createElement('button');
  cancel.type = 'button';
  cancel.className = 'dw-btn';
  cancel.textContent = t('취소');
  cancel.addEventListener('click', () => void invoke('google_cancel'));
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') cancel.click();
  };
  document.addEventListener('keydown', onKey);
  row.append(cancel);
  box.append(title, message, row);
  backdrop.append(box);
  document.body.append(backdrop);
  cancel.focus();
  try {
    return await invoke<string[]>('google_sign_in', { pick });
  } catch (e) {
    if (e !== 'cancelled') notice(googleError(e));
    return null;
  } finally {
    document.removeEventListener('keydown', onKey);
    backdrop.remove();
  }
}

/** 로그인이 끝났으면 한 번 다시 로그인하고 잇는다. 그만두면 null. */
async function signedIn<T>(work: () => Promise<T>): Promise<T | null> {
  try {
    return await work();
  } catch (e) {
    if (e !== 'signed_out') throw e;
    return (await inBrowser(false)) ? work() : null;
  }
}

export interface GoogleHost {
  /** 받은 문서를 경로 없는 새 문서로 열고 탭의 docId를 돌려준다. */
  openUntitled(bytes: Uint8Array, format: Linked['format'], title: string): Promise<string | null>;
}

let busy = false;

/** 구글의 고르기 창에서 고른 문서를 연다. */
export async function openFromGoogle(host: GoogleHost): Promise<void> {
  if (busy) return;
  busy = true;
  try {
    for (const id of (await inBrowser(true)) ?? []) {
      try {
        const { file, b64 } = await invoke<{ file: Linked; b64: string }>('google_fetch', { id });
        const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
        const docId = await host.openUntitled(bytes, file.format, file.name);
        if (docId) links.set(docId, file);
      } catch (e) {
        notice(googleError(e));
      }
    }
  } finally {
    busy = false;
  }
}

export interface Upload {
  docId: string;
  name: string;
  format: Linked['format'];
  /** 올릴 내용. */
  bytes(): Promise<Uint8Array>;
}

const upload = (doc: Upload, bytes: Uint8Array, name: string, over: Linked | null): Promise<Linked | null> =>
  signedIn(() =>
    invoke<Linked>('google_upload', {
      name,
      format: doc.format,
      id: over?.id ?? null,
      stamp: over?.stamp ?? null,
      b64: toBase64(bytes),
    }),
  );

/**
 * 구글 드라이브에 올린다. 구글에서 연 문서면 덮어쓸지 새로 만들지 묻는다. 올린 바이트를 돌려주고,
 * 올리지 않았으면 null이다.
 */
export async function uploadToGoogle(doc: Upload): Promise<Uint8Array | null> {
  if (busy) return null;
  busy = true;
  try {
    const title = doc.name.replace(/\.[^.]+$/, '');
    let over = linkOf(doc.docId);
    if (over && (!over.canEdit || over.format !== doc.format)) over = null;
    if (over) {
      const choice = await chooseDialog({
        title: t('구글 드라이브에 올리기'),
        message: t('덮어쓰면 구글 문서의 내용 전체가 지금 문서로 바뀝니다. 댓글처럼 옮겨지지 않는 것은 없어질 수 있습니다.'),
        options: [
          { value: 'new', label: t('새 구글 문서로 올리기') },
          { value: 'over', label: tx('"{name}"에 덮어쓰기', { name: over.name }) },
        ],
        confirm: t('올리기'),
      });
      if (!choice) return null;
      if (choice === 'new') over = null;
    }
    const bytes = await doc.bytes();
    let done: Linked | null;
    try {
      done = await upload(doc, bytes, title, over);
    } catch (e) {
      if (e !== 'changed') throw e;
      // 남이 고친 내용을 덮어쓰는 길은 두지 않는다.
      const choice = await confirmDialog({
        title: t('그사이 구글에서 문서가 바뀌었습니다'),
        message: t('다른 사람이 고친 내용을 지키려고 덮어쓰지 않았습니다. 지금 문서는 새 구글 문서로 올릴 수 있습니다.'),
        buttons: [t('새 구글 문서로 올리기'), t('취소')],
      });
      if (choice !== 0) return null;
      done = await upload(doc, bytes, title, null);
    }
    if (!done) return null;
    links.set(doc.docId, done);
    notice(tx('구글 드라이브에 올렸습니다: {name}', { name: done.name }));
    return bytes;
  } catch (e) {
    notice(googleError(e));
    return null;
  } finally {
    busy = false;
  }
}

/** 이 컴퓨터에 둔 구글 로그인을 지운다. 열어 둔 문서는 그대로다. */
export async function signOutGoogle(): Promise<void> {
  const out = await invoke<boolean>('google_sign_out').catch(() => null);
  if (out === null) notice(t('구글 로그인 정보를 지우지 못했습니다'));
  else notice(out ? t('구글에서 로그아웃했습니다') : t('구글에 로그인되어 있지 않습니다'));
}
