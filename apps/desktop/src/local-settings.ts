// "로컬 LLM" 창: 이 컴퓨터의 Ollama·LM Studio를 찾아 더하거나, 주소를 적어 회사 서버 등을 더한다.
// 목록과 키는 Rust(src-tauri/src/local/servers.rs)가 맡는다. 넣은 키는 한 번 보낸 뒤 입력 칸에서 지운다.
import { invoke } from '@tauri-apps/api/core';
import { confirmDialog, notice } from './dialog';
import { t, tx } from './i18n';
import { svg } from './icons';

/** Rust `servers::Shown`. */
export interface LocalModel {
  id: string;
  name: string;
  model: string;
  /** 이 컴퓨터 안의 서버. */
  here: boolean;
  host: string;
  /** 이 컴퓨터 밖으로 암호화 없이 나간다. */
  plain: boolean;
}

/** Rust `find::Model`. */
interface FoundModel {
  id: string;
  name: string;
  context: number;
  tools: boolean | null;
  vision: boolean;
  remote: boolean;
}

interface Found {
  app: string;
  kind: 'ollama' | 'openai';
  url: string;
  models: FoundModel[];
}

export const localModels = (): Promise<LocalModel[]> => invoke<LocalModel[]>('local_models');

/** 문서가 어디로 가는지. 로컬 LLM을 쓰는 동안 패널에 늘 보인다. */
export function whereText(model: LocalModel): string {
  if (model.here) return t('문서 내용은 이 컴퓨터 안의 모델로만 갑니다');
  const text = tx('문서 내용은 {host} 서버로 갑니다', { host: model.host });
  return model.plain ? `${text}. ${t('이 주소는 암호화되지 않은 연결입니다')}` : text;
}

/** 로컬 LLM의 까닭과 할 일. 아는 종류가 아니면 null. */
export function localProblem(code: string): string | null {
  switch (code) {
    case 'local-none':
      return t('쓸 로컬 LLM을 아직 더하지 않았습니다');
    case 'local-off':
      return t('모델 서버에 연결하지 못했습니다. 서버가 켜져 있는지, 회사 서버라면 회사 네트워크(VPN)에 연결돼 있는지 확인해 주세요');
    case 'local-no-model':
      return t('서버에 이 모델이 없습니다. 모델을 내려받거나 다른 모델을 골라 주세요');
    case 'local-too-long':
      return t('문서가 이 모델이 한 번에 읽는 길이를 넘습니다. 새 대화로 필요한 쪽만 맡기거나, 문맥 길이가 더 긴 모델을 써 주세요');
    case 'local-no-tools':
      return t('이 모델은 도구를 쓰지 못해 문서를 읽거나 고칠 수 없습니다. 도구 호출을 지원하는 모델을 골라 주세요');
    case 'local-denied':
      return t('서버가 키를 받지 않았습니다. 키를 확인해 주세요');
    case 'local-lost':
      return t('답하는 도중에 서버와 연결이 끊겼습니다. 다시 보내 주세요');
    case 'local-key':
      return t('이 모델의 키를 읽지 못했습니다. 모델을 지우고 다시 더해 주세요');
    case 'remote':
    case 'local-remote':
      return t('Ollama 클라우드 모델입니다. 문서가 이 컴퓨터 밖으로 나가므로 로컬 LLM으로 쓰지 않습니다');
    case 'context':
      return t('문맥 길이가 너무 짧습니다. 서버에서 16,384토큰 이상으로 늘려 주세요');
    case 'address':
      return t('주소를 다시 확인해 주세요. 예: http://192.168.0.10:8000/v1');
    case 'model':
      return t('모델 이름을 적어 주세요');
    case 'name':
      return t('이름은 1자에서 40자까지 적어 주세요');
    default:
      return null;
  }
}

const problemText = (code: unknown): string => localProblem(String(code)) ?? t('모델을 더하지 못했습니다');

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

function row(name: string, detail: string, good: boolean, action?: HTMLButtonElement): HTMLElement {
  const el = element('div', 'agent-row');
  el.dataset.status = good ? 'connected' : 'outdated';
  const icon = element('span', 'agent-icon');
  icon.innerHTML = svg(good ? 'agent-connected' : 'agent-warning');
  const text = element('div', 'agent-text');
  text.append(element('div', '', name), element('div', 'agent-status', detail));
  el.append(icon, text);
  if (action) el.append(action);
  return el;
}

function plainButton(label: string, action: () => void): HTMLButtonElement {
  const el = element('button', 'dw-btn', label);
  el.type = 'button';
  el.addEventListener('click', action);
  return el;
}

let open = false;

/** `onClose`에는 이번에 더한 마지막 모델의 id(없으면 null)를 준다. */
export async function openLocalSettings(onClose?: (added: string | null) => void): Promise<void> {
  if (open) return;
  open = true;
  let added: string | null = null;
  let models: LocalModel[] = [];

  const backdrop = element('div', 'dialog-backdrop');
  const box = element('div', 'dialog');
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  box.setAttribute('aria-label', t('로컬 LLM'));

  const mine = element('div', 'glm-list');
  const found = element('div', 'glm-list');
  const again = plainButton(t('다시 찾기'), () => void search());

  const addressForm = element('form', 'glm-form');
  const url = input('text', t('주소 (예: http://192.168.0.10:8000/v1)'));
  const key = input('password', t('API 키(없으면 비움)'));
  const look = element('button', 'dw-btn', t('모델 찾기'));
  addressForm.append(url, key, look);
  const there = element('div', 'glm-list');
  const label = input('text', t('AI 패널에 보일 이름(비우면 모델 이름)'));
  label.maxLength = 40;
  const labelForm = element('div', 'glm-form');
  labelForm.append(label);

  const buttons = element('div', 'dialog-buttons');
  const closeButton = plainButton(t('닫기'), () => close());
  buttons.append(closeButton);
  box.append(
    element('div', 'dialog-title', t('로컬 LLM')),
    element(
      'div',
      'dialog-message',
      t('이 컴퓨터나 회사 서버에서 돌고 있는 모델로 문서 일을 합니다. 문서 내용은 여기서 고른 주소로만 보냅니다.'),
    ),
    element('div', 'glm-heading', t('AI 패널에서 쓰는 모델')),
    mine,
    element('div', 'glm-heading', t('이 컴퓨터에서 찾은 모델')),
    found,
    again,
    element('div', 'glm-heading', t('주소로 더하기')),
    addressForm,
    labelForm,
    there,
    buttons,
  );
  backdrop.append(box);

  let confirming = false;
  const close = (): void => {
    open = false;
    backdrop.remove();
    document.removeEventListener('keydown', onKey);
    onClose?.(added);
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape' && !confirming) close();
  };

  const remove = async (model: LocalModel): Promise<void> => {
    confirming = true;
    const choice = await confirmDialog({
      title: t('로컬 LLM 삭제'),
      message: tx('{name} 모델을 목록에서 지웁니다. 모델 파일은 지우지 않습니다.', { name: model.name }),
      buttons: [t('삭제'), t('취소')],
    });
    confirming = false;
    if (choice !== 0) return;
    await invoke('local_model_remove', { id: model.id }).catch((code) => notice(problemText(code)));
    if (added === model.id) added = null;
    await refresh();
  };

  const refresh = async (): Promise<void> => {
    models = await localModels().catch(() => []);
    mine.replaceChildren(
      ...(models.length
        ? models.map((model) => {
            const del = plainButton(t('삭제'), () => void remove(model));
            del.setAttribute('aria-label', `${model.name} ${t('삭제')}`);
            return row(model.name, `${model.model} · ${model.here ? t('이 컴퓨터') : model.host}`, true, del);
          })
        : [element('div', 'glm-hint', t('아직 없습니다'))]),
    );
  };

  const add = async (from: Found, model: FoundModel, secret: string, name: string): Promise<void> => {
    try {
      const made = await invoke<LocalModel>('local_model_add', {
        added: { name, kind: from.kind, url: from.url, model, context: 0, key: secret },
      });
      added = made.id;
      key.value = label.value = '';
      there.replaceChildren();
      notice(tx('{name} 모델을 더했습니다', { name: made.name }));
    } catch (code) {
      notice(problemText(code));
    }
    await refresh();
  };

  /** 찾은 모델 한 줄. 쓸 수 없는 모델은 까닭을 적고 단추를 두지 않는다. */
  const foundRow = (from: Found, model: FoundModel, secret: string, name = () => ''): HTMLElement => {
    const why = model.remote
      ? localProblem('remote')
      : model.tools === false
        ? localProblem('local-no-tools')
        : model.context > 0 && model.context < 16_384
          ? localProblem('context')
          : null;
    const size = model.context ? tx('문맥 {n}토큰', { n: model.context.toLocaleString() }) : '';
    const detail = why ?? [from.app, size].filter(Boolean).join(' · ');
    const action = why ? undefined : plainButton(t('추가'), () => void add(from, model, secret, name()));
    action?.setAttribute('aria-label', `${model.name} ${t('추가')}`);
    return row(model.name, detail, !why, action);
  };

  const search = async (): Promise<void> => {
    again.disabled = true;
    found.replaceChildren(element('div', 'glm-hint', t('찾는 중')));
    const list = await invoke<Found[]>('local_models_found').catch(() => []);
    const rows = list.flatMap((from) =>
      from.models.length
        ? from.models.map((model) => foundRow(from, model, ''))
        : [element('div', 'glm-hint', tx('{app}에 내려받은 모델이 없습니다', { app: from.app }))],
    );
    found.replaceChildren(
      ...(rows.length ? rows : [element('div', 'glm-hint', t('켜져 있는 Ollama나 LM Studio가 없습니다'))]),
    );
    again.disabled = false;
  };

  addressForm.addEventListener('submit', (e) => {
    e.preventDefault();
    void (async () => {
      look.disabled = true;
      there.replaceChildren(element('div', 'glm-hint', t('찾는 중')));
      const secret = key.value;
      try {
        const from = await invoke<Found>('local_models_at', { url: url.value, key: secret });
        // 목록에 없는 이름(별칭)을 쓰는 서버도 있어 이름을 직접 적을 수 있게 한다.
        const typed = element('form', 'glm-form');
        const model = input('text', t('목록에 없으면 모델 이름'));
        typed.append(model, element('button', 'dw-btn', t('추가')));
        typed.addEventListener('submit', (event) => {
          event.preventDefault();
          const id = model.value.trim();
          void add(from, { id, name: id, context: 0, tools: null, vision: false, remote: false }, secret, label.value);
        });
        there.replaceChildren(...from.models.map((each) => foundRow(from, each, secret, () => label.value)), typed);
      } catch (code) {
        there.replaceChildren(element('div', 'glm-hint', localProblem(String(code)) ?? t('이 주소에서 모델 목록을 읽지 못했습니다')));
      }
      look.disabled = false;
    })();
  });
  backdrop.addEventListener('click', (e) => {
    if (e.target === backdrop) close();
  });
  document.addEventListener('keydown', onKey);
  document.body.append(backdrop);
  closeButton.focus();
  await Promise.all([refresh(), search()]);
}
