// 프로필(계정) 창: 이름·에이전트·설정 폴더를 더하고 빼며, 로그인할 Terminal 창을 연다. 로그인은
// 사용자가 그 창에서 CLI로 한다. 화면도 앱도 토큰을 다루지 않는다.
import { AGENTS, PROFILE_AGENTS, agent, type Profile } from './ai-client';
import { button, el, iconLine } from './ai-cards';
import { notice } from './dialog';
import { t } from './i18n';
import { isWindows } from './platform';

function errorText(code: unknown): string {
  switch (code) {
    case 'name':
      return t('이름은 1자에서 32자까지 적어 주세요');
    case 'folder':
      return t('설정 폴더를 다시 확인해 주세요');
    case 'unreadable':
      return t('Claude Code 설정 파일을 읽을 수 없어 바꾸지 않았습니다');
    case 'no-config':
      return t('Claude Code를 한 번 실행한 뒤에 설정할 수 있습니다');
    default:
      return t('프로필을 저장하지 못했습니다');
  }
}

function textInput(label: string): HTMLInputElement {
  const input = el('input', 'glm-input');
  input.type = 'text';
  input.placeholder = label;
  input.setAttribute('aria-label', label);
  input.autocomplete = 'off';
  input.spellcheck = false;
  return input;
}

const agentName = (id: string): string => AGENTS.find((each) => each.id === id)?.name ?? id;

let open = false;

export async function openProfiles(onClose: () => void): Promise<void> {
  if (open) return;
  open = true;

  const backdrop = el('div', 'dialog-backdrop');
  const box = el('div', 'dialog');
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  const list = el('div', 'glm-list');

  const trustBox = el('div', 'trust-box');
  const form = el('form', 'glm-form profile-form');
  const name = textInput(t('이름'));
  const kind = el('select', 'glm-input');
  kind.setAttribute('aria-label', t('에이전트'));
  for (const id of PROFILE_AGENTS) {
    const option = el('option', '', agentName(id));
    option.value = id;
    kind.append(option);
  }
  const folder = textInput(t('설정 폴더(비우면 앱이 만듭니다)'));
  const add = el('button', 'dw-btn', t('추가'));
  form.append(name, kind, folder, add);
  // agy·muse는 앱이 만든 설정 폴더만 쓴다.
  const syncFolder = (): void => {
    const own = kind.value === 'agy' || kind.value === 'muse';
    folder.disabled = own;
    if (own) folder.value = '';
  };
  kind.addEventListener('change', syncFolder);

  const close = (): void => {
    open = false;
    backdrop.remove();
    document.removeEventListener('keydown', onKey);
    onClose();
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') close();
  };
  const closeButton = button(t('닫기'), close);
  const buttons = el('div', 'dialog-buttons');
  buttons.append(closeButton);
  box.append(
    el('div', 'dialog-title', t('프로필')),
    el(
      'div',
      'dialog-message',
      isWindows
        ? t('계정마다 설정 폴더를 따로 둡니다. 로그인은 새 콘솔 창에서 한 번 해 주세요.')
        : t('계정마다 설정 폴더를 따로 둡니다. 로그인은 Terminal 창에서 한 번 해 주세요.'),
    ),
    list,
    form,
    trustBox,
    buttons,
  );
  backdrop.append(box);

  const row = (profile: Profile): HTMLElement => {
    const element = el('div', 'agent-row');
    const text = el('div', 'agent-text');
    text.append(
      el('div', '', `${agentName(profile.agent)} / ${profile.name}`),
      el('div', 'agent-status', profile.dir),
    );
    const login = button(t('로그인'), () => {
      void agent.openTerminal(profile.agent, profile.id).catch(() => notice(isWindows ? t('콘솔 창을 열지 못했습니다') : t('Terminal 창을 열지 못했습니다')));
    });
    // 폴더(로그인)는 남기고 목록에서만 뺀다.
    const remove = button(t('목록에서 빼기'), () => {
      void agent
        .removeProfile(profile.id)
        .catch((code) => notice(errorText(code)))
        .then(refresh);
    });
    element.append(text, login, remove);
    return element;
  };

  const refresh = async (): Promise<void> => {
    const profiles = await agent.profiles().catch(() => []);
    list.replaceChildren(
      ...(profiles.length ? profiles.map(row) : [el('div', 'glm-hint', t('만든 프로필이 없습니다'))]),
    );
  };

  // Claude Code의 "이 폴더를 믿습니까"(터미널 창의 세션 폴더). 사용자가 누를 때만 설정 파일에 적는다.
  const refreshTrust = async (): Promise<void> => {
    const info = await agent.trustStatus().catch(() => null);
    trustBox.replaceChildren();
    if (!info) return;
    switch (info.state) {
      case 'trusted':
        trustBox.append(iconLine('agent-connected', t('터미널 창의 세션 폴더를 Claude Code가 믿고 있습니다'), 'trust-state'));
        return;
      case 'no-config':
        trustBox.append(
          iconLine('agent-absent', t('Claude Code를 한 번 실행하면 폴더 신뢰를 설정할 수 있습니다'), 'trust-state'),
        );
        return;
      case 'unreadable':
        trustBox.append(
          iconLine('agent-warning', t('Claude Code 설정 파일을 읽을 수 없어 폴더 신뢰를 바꾸지 않습니다'), 'trust-state'),
        );
        return;
      case 'not-trusted': {
        const set = button(t('이 폴더를 믿는다고 표시'), () => {
          set.disabled = true;
          void agent
            .trustSet()
            .catch((code) => notice(errorText(code)))
            .then(refreshTrust);
        });
        trustBox.append(
          iconLine('shield', t('터미널 창의 폴더 신뢰'), 'trust-state'),
          el(
            'div',
            'glm-hint',
            t(
              'Claude Code는 처음 연 폴더에서 "이 폴더를 믿습니까?"라고 묻고, 기본 답은 종료입니다. 터미널 창은 앱이 만든 폴더에서 열리므로, 원하시면 그 폴더들을 믿는다고 Claude Code 설정(.claude.json)에 적어 둡니다. 누르지 않아도 터미널 창에서 직접 답하면 됩니다.',
            ),
          ),
          el('div', 'glm-hint', info.folder),
          set,
        );
      }
    }
  };

  form.addEventListener('submit', (e) => {
    e.preventDefault();
    void agent
      .addProfile(name.value, kind.value, folder.value)
      .then(() => {
        name.value = folder.value = '';
      })
      .catch((code) => notice(errorText(code)))
      .then(refresh);
  });
  backdrop.addEventListener('click', (e) => {
    if (e.target === backdrop) close();
  });
  document.addEventListener('keydown', onKey);
  document.body.append(backdrop);
  closeButton.focus();
  await Promise.all([refresh(), refreshTrust()]);
}
