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

/** 여러 개 가운데 하나를 고르는 창. 고른 값, 취소면 null. */
export function chooseDialog<T extends string>(opts: {
  title: string;
  /** 제목 아래 안내. */
  message?: string;
  options: Array<{ value: T; label: string }>;
  selected?: T;
  confirm: string;
}): Promise<T | null> {
  return new Promise((resolve) => {
    const backdrop = document.createElement('div');
    backdrop.className = 'dialog-backdrop';
    const box = document.createElement('form');
    box.className = 'dialog';
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    const title = document.createElement('div');
    title.className = 'dialog-title';
    title.textContent = opts.title;
    const list = document.createElement('div');
    list.className = 'dialog-choices';
    list.setAttribute('role', 'radiogroup');
    list.setAttribute('aria-label', opts.title);
    const selected = opts.selected ?? opts.options[0]?.value;
    for (const option of opts.options) {
      const row = document.createElement('label');
      row.className = 'dialog-choice';
      const radio = document.createElement('input');
      radio.type = 'radio';
      radio.name = 'choice';
      radio.value = option.value;
      radio.checked = option.value === selected;
      row.addEventListener('dblclick', () => box.requestSubmit());
      row.append(radio, document.createTextNode(option.label));
      list.append(row);
    }
    const buttons = document.createElement('div');
    buttons.className = 'dialog-buttons';
    const ok = document.createElement('button');
    ok.type = 'submit';
    ok.className = 'dw-btn primary';
    ok.textContent = opts.confirm;
    const cancel = document.createElement('button');
    cancel.type = 'button';
    cancel.className = 'dw-btn';
    cancel.textContent = t('취소');
    buttons.append(ok, cancel);
    box.append(title);
    if (opts.message) {
      const message = document.createElement('div');
      message.className = 'dialog-message';
      message.textContent = opts.message;
      box.append(message);
    }
    box.append(list, buttons);
    backdrop.append(box);
    document.body.append(backdrop);

    const finish = (value: T | null): void => {
      backdrop.remove();
      document.removeEventListener('keydown', onKey);
      resolve(value);
    };
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') finish(null);
    };
    document.addEventListener('keydown', onKey);
    cancel.addEventListener('click', () => finish(null));
    box.addEventListener('submit', (e) => {
      e.preventDefault();
      finish((box.querySelector<HTMLInputElement>('input:checked')?.value as T | undefined) ?? null);
    });
    box.querySelector<HTMLInputElement>('input:checked')?.focus();
  });
}

/** 0.5초 넘게 걸리는 일에 띄우는 진행 표시. 돌려주는 함수를 부르면 걷는다. */
export function busy(message: string, delayMs = 500): () => void {
  let el: HTMLElement | null = null;
  const timer = setTimeout(() => {
    el = document.createElement('div');
    el.className = 'notice busy';
    el.setAttribute('role', 'status');
    const spinner = document.createElement('span');
    spinner.className = 'office-spinner';
    el.append(spinner, document.createTextNode(message));
    document.body.append(el);
  }, delayMs);
  return () => {
    clearTimeout(timer);
    el?.remove();
  };
}
