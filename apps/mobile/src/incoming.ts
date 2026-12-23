// 앱이 이미 켜져 있을 때 다른 앱이 넘긴 문서를 받는다.
// iOS는 Rust(src-tauri/src/ios.rs)가 받은 파일을 incoming/에 복사한 뒤 "incoming" 이벤트를 보낸다.
// 처음 켤 때는 boot()의 importIncoming이 줍고, 이 이벤트는 켜져 있는 동안 들어온 문서를 맡는다.
// Android도 공유 파일 복사를 끝내면 같은 이벤트를 보낸다(UI 스레드 밖에서 복사한다).
import { listen } from '@tauri-apps/api/event';
import { importIncoming } from './docs';
import type { DocMeta } from './docs';

/** 들어온 문서를 받을 때마다 onDoc을 부른다. 등록이 끝나면 resolve하고 "다시 줍기" 함수를 돌려준다(데스크톱 개발 브라우저에서는 조용히 넘어간다). */
export async function listenIncoming(onDoc: (meta: DocMeta) => void | Promise<void>): Promise<() => void> {
  // 이벤트와 등록 직후의 한 번이 겹쳐도 같은 문서가 두 번 열리지 않게 차례로 줄 세운다(받은 쪽이 비우면 뒤는 null).
  let chain: Promise<void> = Promise.resolve();
  const pull = () => {
    chain = chain.then(async () => {
      // 부팅 때의 importIncoming이 이미 옮겼으면 null이 온다.
      const meta = await importIncoming().catch(() => null);
      if (meta) await onDoc(meta);
    }).catch(() => {});
    return chain;
  };
  try {
    await listen('incoming', () => { void pull(); });
  } catch {
    return () => {}; // Tauri 밖(개발 브라우저)에서는 받을 문서가 없다
  }
  // 돌려주는 함수: 부팅 때의 가져오기 뒤, 등록 전에 복사가 끝나 이벤트를 놓친 문서를 한 번 더 줍는다(폴더가 비면 null).
  return () => { void pull(); };
}
