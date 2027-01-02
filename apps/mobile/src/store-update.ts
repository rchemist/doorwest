// 스토어에 새 버전이 있으면 첫 화면에 알린다. 하루에 한 번 확인하고, "나중에"를 누르면 이레 동안 쉰다. 설정에서 끌 수 있다.
// Android는 Google Play가 앱 안에서 받아 설치하고(UpdateBridge.kt), iOS는 App Store를 연다(store_version.rs).
// 확인하며 보내는 것은 없다. 인터넷이 없으면 조용히 넘어간다.
import { invoke } from '@tauri-apps/api/core';
import { openExternal } from './external';
import { t } from './i18n';
import { nextCheck } from './store-update-due';

const KEY = 'dw.storeUpdateNext';
const OFF = 'dw.storeUpdateOff';
const APP_STORE = 'https://apps.apple.com/app/id6837432419';
const PLAY = 'https://play.google.com/store/apps/details?id=io.rchemist.doorwest';

type Bridge = { check(): void; start(): void; finish(): void };
type State = 'available' | 'none' | 'ready' | 'failed';
const bridge = (): Bridge | undefined => (window as unknown as { DoorWestUpdate?: Bridge }).DoorWestUpdate;

const wait = (what: 'checked' | 'later'): void => {
  try { localStorage.setItem(KEY, String(nextCheck(Date.now(), what))); } catch { /* 기억만 못 한다 */ }
};
const due = (): boolean => {
  try { return Date.now() >= (Number(localStorage.getItem(KEY)) || 0); } catch { return true; }
};

export const storeUpdateOn = (): boolean => {
  try { return localStorage.getItem(OFF) !== '1'; } catch { return true; }
};
export function setStoreUpdateOn(on: boolean): void {
  try { if (on) { localStorage.removeItem(OFF); localStorage.removeItem(KEY); } else localStorage.setItem(OFF, '1'); } catch { /* 기억만 못 한다 */ }
}

export function startStoreUpdate(box: HTMLElement, onFail: () => void): void {
  const card = (title: string, body: string, act: string, run: () => void): void => {
    box.innerHTML = `
      <p class="t">${title}</p>
      <p class="s">${body}</p>
      <div class="acts">
        <button type="button" class="link" data-act="go">${act}</button>
        <button type="button" class="link quiet" data-act="later">${t("나중에")}</button>
      </div>`;
    box.querySelector('[data-act="go"]')!.addEventListener('click', run);
    box.querySelector('[data-act="later"]')!.addEventListener('click', () => { wait('later'); box.hidden = true; });
    box.hidden = false;
  };
  const store = (url: string) => () => void openExternal(url).then((ok) => { if (!ok) onFail(); });
  const offer = (run: () => void): void =>
    card(t("새 버전이 나왔어요"), t("업데이트해도 문서와 설정은 그대로 남아요."), t("업데이트"), run);

  const android = bridge();
  (window as unknown as { __dwUpdate?: (state: State) => void }).__dwUpdate = (state) => {
    wait('checked');
    if (state === 'available') offer(() => { box.hidden = true; android?.start(); });
    else if (state === 'ready') card(t("새 버전을 받았어요"), t("앱을 다시 켜면 설치돼요. 고치던 문서가 있으면 먼저 마쳐 주세요."), t("지금 다시 켜기"), () => android?.finish());
    else if (state === 'failed') offer(store(PLAY));
    else box.hidden = true;
  };

  const look = async (): Promise<void> => {
    if (!box.hidden || !storeUpdateOn() || !due()) return;
    if (android) return android.check();
    const version = await invoke<string | null>('store_version').catch(() => null);
    wait('checked');
    if (version) offer(store(APP_STORE));
  };
  setTimeout(() => void look(), 3000);
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible') void look(); });
}
