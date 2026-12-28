// 폰·패드용 앱을 Mac에서 켰을 때만 첫 화면에 PC용 도어웨스트를 안내한다.
// App Store는 M1 이상 Mac에도 아이패드 앱을 함께 보여 주므로 PC용으로 알고 받는 분이 있다.
import { invoke } from '@tauri-apps/api/core';
import { openExternal } from './external';
import { getLocale, t } from './i18n';

const CLOSED_KEY = 'dw.macNoticeClosed';

/** PC용을 받는 홈페이지 주소. 한국어가 아니면 영어 쪽을 연다. */
export const pcAppUrl = (locale: string): string => `https://rchemist.io/doorwest${locale === 'ko' ? '' : '/en'}`;

const closed = () => { try { return localStorage.getItem(CLOSED_KEY) === '1'; } catch { return false; } };

export async function showMacNotice(box: HTMLElement, onFail: () => void): Promise<void> {
  if (closed()) return;
  // iOS 앱이 아니거나 물어보지 못하면 안내하지 않는다.
  if ((await invoke<boolean>('ios_app_on_mac').catch(() => false)) !== true) return;
  box.innerHTML = `
    <p class="t">${t("Mac에서는 PC용 도어웨스트가 따로 있어요")}</p>
    <p class="s">${t("지금 앱은 아이폰·아이패드용이에요. PC용은 홈페이지에서 무료로 받을 수 있어요.")}</p>
    <div class="acts">
      <button type="button" class="link" data-act="get">${t("PC용 받기")}</button>
      <button type="button" class="link quiet" data-act="close">${t("닫기")}</button>
    </div>`;
  box.querySelector('[data-act="get"]')!.addEventListener('click', () => {
    void openExternal(pcAppUrl(getLocale())).then((ok) => { if (!ok) onFail(); });
  });
  box.querySelector('[data-act="close"]')!.addEventListener('click', () => {
    box.hidden = true;
    try { localStorage.setItem(CLOSED_KEY, '1'); } catch { /* 기억만 못 한다 */ }
  });
  box.hidden = false;
}
