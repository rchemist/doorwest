// 편집기 iframe의 "붙이기"를 앱의 네이티브 붙이기로 돌린다.
//
// studio의 edit:paste(도구 막대·오른쪽 클릭 메뉴·명령 찾기)는 document.execCommand('paste')를
// 부르는데, WebKit은 사용자 동작 밖의 이 호출을 막아 아무것도 붙지 않는다. 네이티브 paste:는
// ⌘V와 같은 paste 사건을 입력 칸에 내므로, studio의 붙이기 처리(서식·표·그림)가 그대로 탄다.

type PasteDocument = Pick<Document, 'execCommand'>;

const routed = new WeakSet<PasteDocument>();

/** 문서의 execCommand('paste')만 paste()로 바꾼다. 나머지 명령은 그대로 둔다. */
export function routePaste(doc: PasteDocument, paste: () => void): void {
  if (routed.has(doc)) return;
  routed.add(doc);
  const original = doc.execCommand.bind(doc);
  doc.execCommand = (command: string, showUI?: boolean, value?: string): boolean => {
    if (command.toLowerCase() !== 'paste') return original(command, showUI, value);
    paste();
    return true;
  };
}
