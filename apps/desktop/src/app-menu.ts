// 앞 탭의 메뉴를 모아 각 플랫폼에 건넨다. 병합은 menu-model.ts, 그리기는 win-menu.ts(Windows)와
// shell.rs(맥 시스템 메뉴)가 한다.
import { invoke } from '@tauri-apps/api/core';
import { googleReady } from './google';
import { HwpEditor } from './hwp-editor';
import type { StudioMenuNode } from './hwp-sdk';
import { t } from './i18n';
import { buildMenus, forMac, menuRefresher, type Menu, type MenuKind } from './menu-model';
import { officeKindOf } from './office';
import type { Tab } from './tabs';

export function menuKind(tab: Tab | null): MenuKind {
  const kind = tab?.record.kind;
  if (kind === 'hwp' || kind === 'hwpx') return 'hwp';
  return kind && officeKindOf(kind) ? 'office' : 'home';
}

/** 지금 탭의 메뉴. HWP 편집기의 메뉴는 읽는 순간의 상태다(뜨는 중·실패면 앱 항목만). */
export async function readMenus(tab: Tab | null): Promise<Menu[]> {
  let model: StudioMenuNode[] | null = null;
  const studio = tab?.editor instanceof HwpEditor ? tab.editor.studioInstance : null;
  if (studio) {
    try {
      const read = await studio.commands.menuModel();
      if (Array.isArray(read)) model = read;
    } catch {
      // 메뉴를 못 읽는 studio — 앱 항목만 둔다.
    }
  }
  return buildMenus(menuKind(tab), model, t, googleReady());
}

/** 맥 시스템 메뉴를 앞 탭에 맞춘다. 탭·편집기 준비·선택·내용이 바뀌거나 명령을 실행한 뒤 부른다. */
export function macMenu(activeTab: () => Tab | null): { request: () => void; forget: () => void } {
  return menuRefresher({
    delayMs: 250,
    target: activeTab,
    read: async () => forMac(await readMenus(activeTab())),
    apply: (menus) => {
      const t0 = performance.now();
      void invoke('menu_set', { menus })
        .then(() => invoke('dw_log', { msg: `menu_set ms=${Math.round(performance.now() - t0)}` }))
        .catch((error) => invoke('dw_log', { msg: `menu_set_failed ${String(error)}` }).catch(() => {}));
    },
  });
}
