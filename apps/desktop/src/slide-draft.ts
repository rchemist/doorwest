// 슬라이드의 임시 보관본은 ODP다: PPTX로 내보내면 LibreOffice가 문서의 되돌리기 기록을 건드릴 수
// 있다. 되살린 PPTX는 ODP를 거치므로 원본과 달라질 수 있다. 여기는 바이트만 보는 순수 규칙이다
// (fixtures/slide-draft.test.mjs).

const ODP_MIME = 'application/vnd.oasis.opendocument.presentation';

/** ODF는 압축하지 않은 `mimetype`을 zip의 첫 항목으로 둔다. */
export function isOdp(bytes: Uint8Array): boolean {
  const head = String.fromCharCode(...bytes.subarray(0, 38 + ODP_MIME.length));
  return head.startsWith('PK\x03\x04') && head.slice(30) === `mimetype${ODP_MIME}`;
}

/**
 * 엔진에 줄 파일 이름: 내용이 ODP면 확장자를 맞춘다. 옛 형식 이름에 든 zip(고친 DOC의 보관본, 이름만
 * 옛 형식인 파일)은 새 형식이다.
 */
export function loadName(bytes: Uint8Array, name: string): string {
  if (isOdp(bytes) && !/\.odp$/i.test(name)) return `${name.replace(/\.[^./\\]*$/, '')}.odp`;
  const zip = bytes[0] === 0x50 && bytes[1] === 0x4b;
  return zip ? name.replace(/\.(doc|xls|ppt)$/i, '.$1x') : name;
}

/** PPTX에 다이어그램이 있는가. ODP를 거치면 도형 묶음이 된다. zip의 항목 이름은 압축되지 않는다. */
export function hasDiagram(pptx: Uint8Array): boolean {
  const name = new TextEncoder().encode('ppt/diagrams/');
  for (let at = pptx.indexOf(name[0]); at >= 0; at = pptx.indexOf(name[0], at + 1)) {
    if (name.every((byte, i) => pptx[at + i] === byte)) return true;
  }
  return false;
}
