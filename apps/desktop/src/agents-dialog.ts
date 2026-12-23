// "다른 AI 앱에 연결" 창. 상태 판정과 설정 파일 쓰기는 Rust(src-tauri/src/mcp/register.rs)가 한다.
import { invoke } from '@tauri-apps/api/core';
import { notice } from './dialog';
import { t } from './i18n';
import { svg } from './icons';

type State = 'not-installed' | 'available' | 'connected' | 'outdated' | 'occupied' | 'unreadable';

interface AgentStatus {
  id: string;
  name: string;
  status: State;
  config: string;
}

const ICONS: Record<State, string> = {
  'not-installed': 'agent-absent',
  available: 'agent-available',
  connected: 'agent-connected',
  outdated: 'agent-warning',
  occupied: 'agent-warning',
  unreadable: 'agent-warning',
};

function statusText(state: State): string {
  switch (state) {
    case 'not-installed':
      return t('설치되어 있지 않음');
    case 'available':
      return t('연결할 수 있음');
    case 'connected':
      return t('연결됨');
    case 'outdated':
      return t('앱 위치가 바뀌어 다시 연결해야 합니다');
    case 'occupied':
      return t('같은 이름(doorwest)을 다른 프로그램이 쓰고 있어 바꾸지 않습니다');
    case 'unreadable':
      return t('설정 파일을 읽을 수 없어 바꾸지 않습니다');
  }
}

function errorText(code: unknown, connecting: boolean): string {
  switch (code) {
    case 'occupied':
      return statusText('occupied');
    case 'unreadable':
      return statusText('unreadable');
    case 'changed':
      return t('설정 파일이 그사이에 바뀌었습니다. 다시 눌러 주세요');
    case 'translocated':
      return t('응용 프로그램 폴더로 옮긴 뒤 연결해 주세요');
    case 'skill':
      return connecting
        ? t('연결은 했지만 사용 안내(스킬)는 설치하지 못했습니다')
        : t('사용 안내(스킬) 파일을 지우지 못했습니다');
    default:
      return t('설정 파일을 쓰지 못했습니다');
  }
}

let open = false;

export async function openAgentsDialog(): Promise<void> {
  if (open) return;
  open = true;

  const backdrop = document.createElement('div');
  backdrop.className = 'dialog-backdrop';
  const box = document.createElement('div');
  box.className = 'dialog';
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  const title = document.createElement('div');
  title.className = 'dialog-title';
  title.textContent = t('다른 AI 앱에 연결');
  const message = document.createElement('div');
  message.className = 'dialog-message';
  message.textContent = t('연결하면 그 앱의 AI가 도어웨스트에 열린 문서를 읽고 고치고 저장할 수 있습니다.');
  const list = document.createElement('div');
  const buttons = document.createElement('div');
  buttons.className = 'dialog-buttons';
  const closeButton = document.createElement('button');
  closeButton.type = 'button';
  closeButton.className = 'dw-btn';
  closeButton.textContent = t('닫기');
  buttons.append(closeButton);
  box.append(title, message, list, buttons);
  backdrop.append(box);

  const close = (): void => {
    open = false;
    backdrop.remove();
    document.removeEventListener('keydown', onKey);
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') close();
  };
  closeButton.addEventListener('click', close);
  backdrop.addEventListener('click', (e) => {
    if (e.target === backdrop) close();
  });
  document.addEventListener('keydown', onKey);
  document.body.append(backdrop);
  closeButton.focus();

  const refresh = async (): Promise<void> => {
    try {
      const agents = await invoke<AgentStatus[]>('mcp_agents_status');
      list.replaceChildren(...agents.map(row));
    } catch {
      notice(t('연결 상태를 읽지 못했습니다'));
    }
  };

  const change = async (id: string, connecting: boolean): Promise<void> => {
    for (const b of list.querySelectorAll('button')) b.disabled = true;
    try {
      await invoke(connecting ? 'mcp_agent_connect' : 'mcp_agent_disconnect', { id });
      notice(connecting ? t('연결했습니다. 그 앱을 다시 시작하면 적용됩니다') : t('연결을 끊었습니다'));
    } catch (code) {
      notice(errorText(code, connecting));
    }
    await refresh();
  };

  const action = (agent: AgentStatus, label: string, connecting: boolean): HTMLButtonElement => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'dw-btn';
    b.textContent = label;
    b.setAttribute('aria-label', `${agent.name} ${label}`);
    b.addEventListener('click', () => void change(agent.id, connecting));
    return b;
  };

  const row = (agent: AgentStatus): HTMLElement => {
    const el = document.createElement('div');
    el.className = 'agent-row';
    el.dataset.status = agent.status;
    el.title = agent.config;
    const icon = document.createElement('span');
    icon.className = 'agent-icon';
    icon.innerHTML = svg(ICONS[agent.status]);
    const text = document.createElement('div');
    text.className = 'agent-text';
    const name = document.createElement('div');
    name.textContent = agent.name;
    const status = document.createElement('div');
    status.className = 'agent-status';
    status.textContent = statusText(agent.status);
    text.append(name, status);
    el.append(icon, text);
    if (agent.status === 'available') el.append(action(agent, t('연결'), true));
    if (agent.status === 'outdated') el.append(action(agent, t('다시 연결'), true));
    if (agent.status === 'connected' || agent.status === 'outdated') {
      el.append(action(agent, t('연결 끊기'), false));
    }
    return el;
  };

  await refresh();
}
