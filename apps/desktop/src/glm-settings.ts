// 설정의 "GLM 키" 구역. 키 보관·배정·한도 조회는 Rust(src-tauri/src/glm)가 한다. 화면은 별칭과
// 한도만 받고, 넣은 키 값은 Rust로 한 번 보낸 뒤 입력 칸에서 지운다.
import { invoke } from '@tauri-apps/api/core';
import { confirmDialog, notice } from './dialog';
import { t, tx } from './i18n';
import { svg } from './icons';
import { isWindows } from './platform';

export interface Limit {
  kind: string;
  window: string;
  percentage: number | null;
  /** epoch 초 */
  reset_at: number | null;
}

interface KeyStatus {
  alias: string;
  resting_sec: number;
  limits: Limit[];
  error: string | null;
}

interface GlmSettings {
  keys: KeyStatus[];
  models: string[];
}

function statusText(key: KeyStatus): string {
  const parts: string[] = [];
  if (key.resting_sec > 0) {
    parts.push(tx('한도에 걸려 {n}분 뒤에 다시 씁니다', { n: Math.ceil(key.resting_sec / 60) }));
  }
  for (const limit of key.limits) {
    if (limit.percentage === null) continue;
    const name = limit.kind === 'mcp' ? `${limit.window} MCP` : limit.window;
    parts.push(`${name} ${Math.round(limit.percentage)}%`);
  }
  if (key.error !== null) parts.push(t('한도를 읽지 못했습니다'));
  return parts.length ? parts.join(' · ') : t('한도를 아직 읽지 않았습니다');
}

function errorText(code: unknown): string {
  switch (code) {
    case 'alias':
      return t('별칭은 1자에서 32자까지 적어 주세요');
    case 'key':
      return t('키를 다시 확인해 주세요');
    case 'exists':
      return t('같은 별칭이 이미 있습니다');
    default:
      return isWindows ? t('자격 증명 관리자에 접근하지 못했습니다') : t('키체인에 접근하지 못했습니다');
  }
}

function element<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ''): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  el.className = className;
  el.textContent = text;
  return el;
}

function input(type: string, label: string): HTMLInputElement {
  const el = element('input', 'glm-input');
  el.type = type;
  el.placeholder = label;
  el.setAttribute('aria-label', label);
  el.autocomplete = 'off';
  el.spellcheck = false;
  return el;
}

let open = false;

/** 키마다의 한도(상태 막대). */
export async function glmKeys(): Promise<KeyStatus[]> {
  return (await invoke<GlmSettings>('glm_settings')).keys;
}

export async function openGlmSettings(onClose?: () => void, openLocal?: () => void): Promise<void> {
  if (open) return;
  open = true;

  const backdrop = element('div', 'dialog-backdrop');
  const box = element('div', 'dialog');
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  const message = element(
    'div',
    'dialog-message',
    isWindows
      ? t('키는 이 PC의 Windows 자격 증명 관리자에만 저장합니다. 한 키가 한도에 걸리면 다른 키로 이어서 씁니다.')
      : t('키는 이 Mac의 키체인에만 저장합니다. 한 키가 한도에 걸리면 다른 키로 이어서 씁니다.'),
  );
  const list = element('div', 'glm-list');

  const addForm = element('form', 'glm-form');
  const alias = input('text', t('별칭'));
  const key = input('password', t('API 키'));
  const addButton = element('button', 'dw-btn', t('추가'));
  addForm.append(alias, key, addButton);

  const modelForm = element('form', 'glm-form');
  const models = input('text', t('모델 이름(쉼표로 구분)'));
  const modelButton = element('button', 'dw-btn', t('저장'));
  modelForm.append(models, modelButton);
  const modelHint = element('div', 'glm-hint', t('첫 모델을 기본으로 씁니다. 과부하일 때는 다음 모델로 한 번 옮깁니다.'));

  const localHint = element('div', 'glm-hint', t('이 컴퓨터의 Ollama·LM Studio나 회사 서버의 모델을 AI 패널에 더합니다.'));
  const localButton = element('button', 'dw-btn', t('로컬 LLM 설정 열기'));
  localButton.type = 'button';
  localButton.addEventListener('click', () => {
    close();
    openLocal?.();
  });

  const buttons = element('div', 'dialog-buttons');
  const closeButton = element('button', 'dw-btn', t('닫기'));
  closeButton.type = 'button';
  buttons.append(closeButton);
  box.append(
    element('div', 'dialog-title', t('설정')),
    element('div', 'glm-heading', t('GLM 키')),
    message,
    list,
    addForm,
    element('div', 'glm-heading', t('GLM 모델')),
    modelForm,
    modelHint,
    ...(openLocal ? [element('div', 'glm-heading', t('로컬 LLM')), localHint, localButton] : []),
    buttons,
  );
  backdrop.append(box);

  let confirming = false;
  const close = (): void => {
    open = false;
    window.clearInterval(timer);
    backdrop.remove();
    document.removeEventListener('keydown', onKey);
    onClose?.();
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape' && !confirming) close();
  };

  const remove = async (name: string): Promise<void> => {
    confirming = true;
    const choice = await confirmDialog({
      title: t('GLM 키 삭제'),
      message: isWindows
        ? tx('{name} 키를 자격 증명 관리자에서 지웁니다.', { name })
        : tx('{name} 키를 키체인에서 지웁니다.', { name }),
      buttons: [t('삭제'), t('취소')],
    });
    confirming = false;
    if (choice !== 0) return;
    try {
      await invoke('glm_key_remove', { alias: name });
    } catch (code) {
      notice(errorText(code));
    }
    await refresh();
  };

  const row = (item: KeyStatus): HTMLElement => {
    const el = element('div', 'agent-row');
    el.dataset.status = item.resting_sec > 0 || item.error !== null ? 'outdated' : 'connected';
    const icon = element('span', 'agent-icon');
    icon.innerHTML = svg(el.dataset.status === 'connected' ? 'agent-connected' : 'agent-warning');
    const text = element('div', 'agent-text');
    text.append(element('div', '', item.alias), element('div', 'agent-status', statusText(item)));
    const del = element('button', 'dw-btn', t('삭제'));
    del.type = 'button';
    del.setAttribute('aria-label', `${item.alias} ${t('삭제')}`);
    del.addEventListener('click', () => void remove(item.alias));
    el.append(icon, text, del);
    return el;
  };

  const refresh = async (fillModels = false): Promise<void> => {
    try {
      const settings = await invoke<GlmSettings>('glm_settings');
      list.replaceChildren(
        ...(settings.keys.length ? settings.keys.map(row) : [element('div', 'glm-hint', t('등록한 키가 없습니다'))]),
      );
      if (fillModels) models.value = settings.models.join(', ');
    } catch {
      notice(t('GLM 설정을 읽지 못했습니다'));
    }
  };

  addForm.addEventListener('submit', (e) => {
    e.preventDefault();
    void (async () => {
      addButton.disabled = true;
      try {
        await invoke('glm_key_add', { alias: alias.value, key: key.value });
        alias.value = '';
        key.value = '';
      } catch (code) {
        notice(errorText(code));
      }
      addButton.disabled = false;
      await refresh();
    })();
  });
  modelForm.addEventListener('submit', (e) => {
    e.preventDefault();
    void (async () => {
      try {
        await invoke('glm_models_set', { models: models.value });
        notice(t('모델 목록을 저장했습니다'));
      } catch {
        notice(t('모델 목록을 저장하지 못했습니다'));
      }
      await refresh(true);
    })();
  });
  closeButton.addEventListener('click', close);
  backdrop.addEventListener('click', (e) => {
    if (e.target === backdrop) close();
  });
  document.addEventListener('keydown', onKey);
  document.body.append(backdrop);
  closeButton.focus();

  // 한도는 뒤에서 읽어 오므로 열려 있는 동안 다시 그린다.
  const timer = window.setInterval(() => void refresh(), 5000);
  await refresh(true);
}
