// 앱 안 확인 창(window.confirm·alert 금지 규칙). 지금은 닫기 확인(저장/저장 안 함/취소)에만 쓴다.
import { t } from './i18n';

export interface ConfirmChoice {
  /** 누른 단추의 index. ESC·바깥 클릭은 취소로 본다. */
  index: number;
}

/**
 * 확인 창을 띄우고 누른 단추 index로 끝난다. buttons[0]을 기본(강조) 단추로 둔다.
 */
export function confirmDialog(opts: {
  title: string;
  message: string;
  buttons: string[];
}): Promise<number> {
  return new Promise((resolve) => {
    const backdrop = document.createElement('div');
    backdrop.className = 'dialog-backdrop';
    const box = document.createElement('div');
    box.className = 'dialog';
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    const title = document.createElement('div');
    title.className = 'dialog-title';
    title.textContent = opts.title;
    const message = document.createElement('div');
    message.className = 'dialog-message';
    message.textContent = opts.message;
    const row = document.createElement('div');
    row.className = 'dialog-buttons';

    opts.buttons.forEach((label, i) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = i === 0 ? 'dw-btn primary' : 'dw-btn';
      b.textContent = label;
      b.addEventListener('click', () => finish(i));
      row.append(b);
    });

    box.append(title, message, row);
    backdrop.append(box);
    document.body.append(backdrop);

    const finish = (index: number): void => {
      backdrop.remove();
      document.removeEventListener('keydown', onKey);
      resolve(index);
    };
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') finish(opts.buttons.indexOf(t('취소')) >= 0 ? opts.buttons.indexOf(t('취소')) : opts.buttons.length - 1);
    };
    document.addEventListener('keydown', onKey);
    (box.querySelector('button') as HTMLButtonElement)?.focus();
  });
}

/** 화면 아래에 잠깐 뜨는 알림(오류 번역 등). window.alert 대신 쓴다. */
export function notice(message: string): void {
  const el = document.createElement('div');
  el.className = 'notice';
  el.textContent = message;
  document.body.append(el);
  setTimeout(() => el.remove(), 3500);
}

/** 긴 글을 읽는 창(오픈소스 라이선스 등). 닫기 단추·ESC·바깥 클릭으로 닫는다. */
export function textDialog(title: string, body: string): void {
  const backdrop = document.createElement('div');
  backdrop.className = 'dialog-backdrop';
  const box = document.createElement('div');
  box.className = 'dialog dialog-wide';
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  const head = document.createElement('div');
  head.className = 'dialog-title';
  head.textContent = title;
  const text = document.createElement('pre');
  text.className = 'dialog-text';
  text.textContent = body;
  const row = document.createElement('div');
  row.className = 'dialog-buttons';
  const close = document.createElement('button');
  close.type = 'button';
  close.className = 'dw-btn primary';
  close.textContent = t('닫기');
  row.append(close);
  box.append(head, text, row);
  backdrop.append(box);
  document.body.append(backdrop);
  const finish = (): void => {
    backdrop.remove();
    document.removeEventListener('keydown', onKey);
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') finish();
  };
  document.addEventListener('keydown', onKey);
  close.addEventListener('click', finish);
  backdrop.addEventListener('mousedown', (e) => {
    if (e.target === backdrop) finish();
  });
  close.focus();
}
