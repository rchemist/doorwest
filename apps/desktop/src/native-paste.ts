// 도구 막대의 붙이기: 지금 초점이 있는 입력 칸에 ⌘V(편집 > 붙이기)와 같은 동작을 낸다.
// 클립보드는 웹뷰가 직접 읽으므로 앱은 내용을 읽지도 바꾸지도 않는다(src-tauri/src/webview.rs).

import { invoke } from '@tauri-apps/api/core';

export function nativePaste(): void {
  void invoke('native_paste').catch((error) => {
    void invoke('dw_log', { msg: `native_paste_failed ${String(error)}` }).catch(() => {});
  });
}
