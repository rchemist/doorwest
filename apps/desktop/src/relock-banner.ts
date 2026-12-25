// 받은 원본에는 암호가 있었는데 지금 파일에는 없는 문서에 "다시 암호 걸기"를 권한다.
// 0.3.2까지의 저장이 암호를 말없이 뺐다. 판정은 Rust(src-tauri/src/store/locked.rs).
import { invoke } from '@tauri-apps/api/core';

import { t } from './i18n';
import { svg } from './icons';
import { askNewPassword } from './save-password';

export interface RelockEditor {
  readonly container: HTMLElement;
  readonly sealed: boolean;
  readonly loadFailed: boolean;
  protect(password: string): void;
}

export async function offerRelock(
  editor: RelockEditor,
  doc: () => { id: string; name: string },
  save: () => Promise<boolean>,
): Promise<void> {
  if (editor.sealed || editor.loadFailed) return;
  if ((await invoke<boolean>('doc_relock_offer', { id: doc().id }).catch(() => false)) !== true) return;

  const bar = document.createElement('div');
  bar.className = 'relock';
  bar.setAttribute('role', 'status');
  const text = document.createElement('span');
  text.textContent = t('받은 원본에는 암호가 걸려 있었는데 지금 파일에는 없습니다. 암호 없이 남은 지난 버전은 다시 걸어도 그대로입니다');
  const button = (label: string, icon: string, className: string): HTMLButtonElement => {
    const node = document.createElement('button');
    node.type = 'button';
    node.className = `dw-btn ${className}`;
    node.innerHTML = svg(icon);
    const words = document.createElement('span');
    words.textContent = label;
    node.append(words);
    return node;
  };
  const lock = button(t('다시 암호 걸기'), 'lock', 'primary');
  const close = button(t('닫기'), 'close', '');
  // 걸었거나 닫았으면 이 문서에는 다시 권하지 않는다.
  const settle = (): void => {
    bar.remove();
    void invoke('doc_relock_dismiss', { id: doc().id }).catch(() => {});
  };
  close.addEventListener('click', settle);
  lock.addEventListener('click', () => {
    void (async () => {
      const password = await askNewPassword(doc().name);
      if (password === null) return;
      editor.protect(password);
      lock.disabled = true;
      // 저장하지 못했으면 남겨 둔다.
      if (await save()) settle();
      else lock.disabled = false;
    })();
  });
  bar.append(text, lock, close);
  editor.container.prepend(bar);
}
