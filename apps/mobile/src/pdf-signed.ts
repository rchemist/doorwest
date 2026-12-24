// 전자 서명이 이미 든 PDF인지 본다. 다시 쓰면 서명이 깨지므로 저장 전에 알린다. 폰·PC 앱이 함께 쓴다.

/** 서명 자료(`/ByteRange [a b c d]`)가 있는지. 서명 사전은 압축된 객체 묶음에 넣을 수 없고
 *  이 숫자는 암호화되지 않으므로, 암호 PDF에서도 바이트를 그대로 훑으면 된다. */
export function hasByteRange(bytes: Uint8Array): boolean {
  const key = '/ByteRange';
  for (let i = bytes.indexOf(0x2f); i >= 0; i = bytes.indexOf(0x2f, i + 1)) {
    let k = 1;
    while (k < key.length && bytes[i + k] === key.charCodeAt(k)) k++;
    if (k < key.length) continue;
    const tail = String.fromCharCode(...bytes.subarray(i + k, i + k + 80));
    if (/^\s*\[\s*\d+\s+\d+\s+\d+\s+\d+\s*\]/.test(tail)) return true;
  }
  return false;
}

const seen = new WeakMap<Uint8Array, Promise<boolean>>();

/** ByteRange 서명이 있거나, 값이 든 서명 칸(/FT /Sig + /V)이 있다. 같은 바이트는 한 번만 읽는다. */
export function hasDigitalSignature(bytes: Uint8Array): Promise<boolean> {
  let found = seen.get(bytes);
  if (!found) seen.set(bytes, (found = detect(bytes)));
  return found;
}

async function detect(bytes: Uint8Array): Promise<boolean> {
  if (hasByteRange(bytes)) return true;
  try {
    const { PDFDocument, PDFDict, PDFName } = await import('pdf-lib');
    const doc = await PDFDocument.load(bytes, { ignoreEncryption: true, updateMetadata: false });
    return doc.context.enumerateIndirectObjects().some(([, o]) =>
      o instanceof PDFDict && o.get(PDFName.of('FT')) === PDFName.of('Sig') && o.lookup(PDFName.of('V')) instanceof PDFDict);
  } catch {
    return false; // 읽지 못하는 파일은 저장도 하지 못한다
  }
}
