// 암호 문서를 저장할 때 묻는 창. 암호는 돌려주기만 하고 어디에도 적지 않는다.
import { confirmDialog } from './dialog';
import { t, tx } from './i18n';
import { MIN_PASSWORD, type PasswordAnswer, type PasswordAsker } from './save-protection';

function createPassword(name: string, allowNone = true): Promise<PasswordAnswer> {
  return new Promise((resolve) => {
    const make = (tag: string, className: string, text = ''): HTMLElement => {
      const node = document.createElement(tag);
      node.className = className;
      node.textContent = text;
      return node;
    };
    const backdrop = make('div', 'dialog-backdrop');
    const box = make('form', 'dialog') as HTMLFormElement;
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    const field = (label: string): HTMLInputElement => {
      const wrap = make('label', 'dialog-field', label);
      const input = document.createElement('input');
      input.type = 'password';
      input.autocomplete = 'off';
      input.setAttribute('aria-label', label);
      wrap.append(input);
      box.append(wrap);
      return input;
    };
    box.append(
      make('div', 'dialog-title', t('암호를 걸어 저장')),
      make('div', 'dialog-message', `${name}\n${tx('암호는 {n}자 이상이어야 합니다. 잊으면 문서를 열 수 없습니다.', { n: MIN_PASSWORD })}`),
    );
    const first = field(t('암호'));
    const second = field(t('암호 다시 입력'));
    const error = make('div', 'dialog-error');
    error.setAttribute('role', 'alert');
    const row = make('div', 'dialog-buttons');
    const button = (label: string, type: 'submit' | 'button', className: string): HTMLButtonElement => {
      const b = document.createElement('button');
      b.type = type;
      b.className = className;
      b.textContent = label;
      row.append(b);
      return b;
    };
    button(t('저장'), 'submit', 'dw-btn primary');
    const none = allowNone ? button(t('암호 없이 저장'), 'button', 'dw-btn') : null;
    const cancel = button(t('취소'), 'button', 'dw-btn');
    box.append(error, row);
    backdrop.append(box);
    document.body.append(backdrop);

    const finish = (answer: PasswordAnswer): void => {
      first.value = second.value = '';
      backdrop.remove();
      document.removeEventListener('keydown', onKey);
      resolve(answer);
    };
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') finish(null);
    };
    document.addEventListener('keydown', onKey);
    box.addEventListener('submit', (e) => {
      e.preventDefault();
      if (first.value.length < MIN_PASSWORD) error.textContent = tx('암호를 {n}자 이상 입력해 주세요', { n: MIN_PASSWORD });
      else if (first.value !== second.value) error.textContent = t('두 암호가 서로 다릅니다');
      else finish({ password: first.value });
    });
    none?.addEventListener('click', () => finish('none'));
    cancel.addEventListener('click', () => finish(null));
    first.focus();
  });
}

let open = false;
/** 저장 암호 창이 떠 있다. */
export const askingPassword = (): boolean => open;

/** 창은 하나다. 이미 떠 있으면 이 저장은 그만둔다(null = 취소). */
async function alone(ask: () => Promise<PasswordAnswer>): Promise<PasswordAnswer> {
  if (open) return null;
  open = true;
  try {
    return await ask();
  } finally {
    open = false;
  }
}

/** 암호가 빠진 문서에 새 암호를 건다. '암호 없이'는 고를 것이 아니다. null은 취소. */
export async function askNewPassword(name: string): Promise<string | null> {
  const answer = await alone(() => createPassword(name, false));
  return answer && answer !== 'none' ? answer.password : null;
}

export function passwordAsker(name: () => string): PasswordAsker {
  return {
    create: () => alone(() => createPassword(name())),
    choose: (password) =>
      alone(async () => {
        const choice = await confirmDialog({
          title: t('암호가 걸린 문서입니다'),
          message: name(),
          buttons: [t('암호 걸어 저장'), t('암호 없이 저장'), t('취소')],
        });
        if (choice === 0) return { password };
        return choice === 1 ? 'none' : null;
      }),
  };
}
