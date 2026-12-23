// 화면이 도는 운영체제에 따라 갈리는 표기.
export const isWindows = typeof navigator !== 'undefined' && /Windows/.test(navigator.userAgent);

/** 맥 표기의 단축키(⇧⌘S)를 이 운영체제의 표기로(Windows: Ctrl+Shift+S). */
export function shortcutLabel(mac: string, windows = isWindows): string {
  if (!windows) return mac;
  const key = mac.replace(/[⌘⇧⌥]/g, '');
  return [mac.includes('⌘') && 'Ctrl', mac.includes('⌥') && 'Alt', mac.includes('⇧') && 'Shift', key].filter(Boolean).join('+');
}

/** `/a/b.hwp`나 `C:\a\b.hwp`의 폴더(폴더가 없는 이름은 undefined). */
export function folderOf(path: string): string | undefined {
  const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
  if (cut < 0) return undefined;
  // 뿌리의 구분자(`/`, `C:\`)는 남긴다.
  return cut === 0 || path[cut - 1] === ':' ? path.slice(0, cut + 1) : path.slice(0, cut);
}

export const isAbsolutePath = (path: string): boolean => /^(\/|[A-Za-z]:[\\/]|\\\\)/.test(path);
