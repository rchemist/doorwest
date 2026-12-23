// 바깥 앱으로 열기(D-AND-3·D-AND-4). 웹사이트·문의를 앱 웹뷰 안에서 열면
// 맥락(열던 문서)을 잃으므로, 바깥 앱(시스템 브라우저·메일 앱)으로만 연다.
// Tauri opener 플러그인이 외부 인텐트로 열어 앱 웹뷰는 그대로 둔다.
// 못 열면(메일 앱 없음 등) false를 돌려주고, 화면 전환은 하지 않는다.
// 플러그인은 쓸 때만 읽는다(순수 검사는 플러그인 없이 node에서 시험한다).

const ALLOWED = new Set(['https:', 'mailto:']);

/** 바깥에서 열어도 되는 주소인지. 그 밖(앱 내부·알 수 없는 scheme)은 막는다. */
export function canOpenExternal(url: string): boolean {
  let scheme = '';
  try {
    scheme = new URL(url).protocol;
  } catch {
    return false;
  }
  return ALLOWED.has(scheme);
}

/**
 * 바깥 앱으로 연다. 성공하면 true.
 * 실패(받을 앱 없음 등)하면 false — 부른 쪽이 짧은 안내를 띄우고 현재 화면에 머문다.
 */
export async function openExternal(url: string): Promise<boolean> {
  if (!canOpenExternal(url)) return false;
  try {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(url);
    return true;
  } catch {
    return false;
  }
}
