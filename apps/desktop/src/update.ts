// 새 버전 알림과 업데이트. 하루에 한 번 확인해 탭 위의 막대로 알리고, 누르면 받아서 설치한 뒤 다시 켠다.
// 확인·받기·서명 확인·설치는 Rust(src-tauri/src/update.rs)가 한다.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { notice } from './dialog';
import { t, tx } from './i18n';
import { amount, isDue } from './update-due';

const OFF = 'dw.updateOff';
const CHECKED = 'dw.updateChecked';
const RELEASES = 'https://github.com/rchemist/doorwest/releases';

/** 저장할 것을 묻고 탭의 뒷정리까지 한 뒤 `then`을 부른다. 취소하면 부르지 않는다. */
type Finish = (then: () => Promise<void>) => Promise<void>;
let finish: Finish = (then) => then();
let busy = false;

export const updatesOn = (): boolean => localStorage.getItem(OFF) !== '1';
export function setUpdatesOn(on: boolean): void {
  if (on) localStorage.removeItem(OFF);
  else localStorage.setItem(OFF, '1');
}

const openReleases = (): void => void invoke('open_link', { url: RELEASES }).catch(() => notice(t('링크를 열지 못했습니다')));

function bar(): HTMLElement {
  let node = document.getElementById('update-bar');
  if (!node) {
    node = document.createElement('div');
    node.id = 'update-bar';
    node.className = 'relock';
    node.setAttribute('role', 'status');
    document.getElementById('tabbar')!.before(node);
  }
  return node;
}

type Action = [label: string, run: () => void, primary?: boolean];

function show(text: string, actions: Action[]): void {
  const words = document.createElement('span');
  words.textContent = text;
  const buttons = actions.map(([label, run, primary]) => {
    const node = document.createElement('button');
    node.type = 'button';
    node.className = `dw-btn${primary ? ' primary' : ''}`;
    node.textContent = label;
    node.addEventListener('click', run);
    return node;
  });
  bar().replaceChildren(words, ...buttons);
}

const hide = (): void => document.getElementById('update-bar')?.remove();

function offer(version: string): void {
  show(tx('새 버전이 나왔습니다: {v}', { v: version }), [
    [t('업데이트'), () => void download(), true],
    [t('바뀐 점 보기'), openReleases],
    [t('나중에'), hide],
  ]);
}

function failed(): void {
  show(t('업데이트하지 못했습니다. 내려받기 페이지에서 새 버전을 직접 받을 수 있습니다'), [
    [t('내려받기 페이지 열기'), openReleases, true],
    [t('닫기'), hide],
  ]);
}

async function download(): Promise<void> {
  if (busy) return;
  busy = true;
  show(t('새 버전을 받는 중입니다'), []);
  const words = bar().querySelector('span')!;
  const off = await listen<{ done: number; total: number | null }>('update-progress', ({ payload }) => {
    words.textContent = `${t('새 버전을 받는 중입니다')} (${amount(payload.done, payload.total)})`;
  });
  try {
    await invoke('update_download');
    ready();
  } catch {
    failed();
  } finally {
    off();
    busy = false;
  }
}

function ready(): void {
  show(t('새 버전을 받았습니다. 다시 시작하면 설치됩니다'), [
    [t('다시 시작'), () => void install(), true],
    [t('나중에'), hide],
  ]);
}

async function install(): Promise<void> {
  if (busy) return;
  busy = true;
  try {
    await finish(async () => {
      show(t('새 버전을 설치하는 중입니다'), []);
      try {
        await invoke('update_install');
      } catch {
        failed();
      }
    });
  } finally {
    busy = false;
  }
}

/** 지금 확인한다. `asked`면 사람이 누른 것이라 없을 때와 못 했을 때도 알린다. */
export async function checkUpdates(asked: boolean): Promise<void> {
  if (busy) return;
  try {
    const version = await invoke<string | null>('update_check');
    localStorage.setItem(CHECKED, String(Date.now()));
    if (version) offer(version);
    else if (asked) notice(t('지금 쓰는 버전이 최신입니다'));
  } catch {
    // 인터넷이 없을 수 있다. 저절로 한 확인은 조용히 넘어가고 한 시간 뒤에 다시 본다.
    if (asked) notice(t('새 버전을 확인하지 못했습니다. 인터넷 연결을 확인해 주세요'));
  }
}

/** 켠 뒤 조금 쉬었다가, 그리고 켜 둔 동안 한 시간마다 때가 됐는지 본다. */
export function startUpdates(how: Finish): void {
  finish = how;
  const tick = (): void => {
    const last = Number(localStorage.getItem(CHECKED)) || null;
    if (updatesOn() && !document.getElementById('update-bar') && isDue(Date.now(), last)) void checkUpdates(false);
  };
  setTimeout(tick, 5000);
  setInterval(tick, 60 * 60 * 1000);
}
