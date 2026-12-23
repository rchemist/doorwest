// 암호가 걸린 PDF를 고쳐 저장할 때 쓴다. 저장 엔진(pdf-lib)은 암호 파일을 읽고 쓰지 못하므로,
// 암호를 아는 동안 풀어 평문으로 고치고, 다 쓴 뒤 같은 암호로 다시 잠근다.
// 암호 처리는 pdf-lib 포크(@cantoo/pdf-lib, MIT)가 맡는다. 암호 문서를 저장할 때만 불러온다.

/** 암호(또는 제한만 건 빈 암호)를 풀어 평문 PDF 바이트를 돌려준다. */
export async function unlockPdf(bytes: Uint8Array, password: string): Promise<Uint8Array> {
  const { PDFDocument } = await import('@cantoo/pdf-lib');
  const { PDFDict, PDFInvalidObject, PDFName, PDFStream } = await import('@cantoo/pdf-lib');
  const doc = await PDFDocument.load(bytes, { password, updateMetadata: false });
  // 압축 객체·교차 참조 스트림으로 저장된 문서는 읽은 뒤에도 그 스트림(옛 트레일러의 /Encrypt 항목)과 암호 사전이 일반 객체로 남아
  // 평문 사본이 여전히 암호 문서로 읽힌다. 걷어 낸다(안의 객체는 이미 따로 풀려 있다).
  for (const [ref, o] of doc.context.enumerateIndirectObjects()) {
    const d = o instanceof PDFStream ? o.dict : o instanceof PDFDict ? o : null;
    const type = d?.get(PDFName.of('Type'));
    const isEncryptDict = !!d && d.get(PDFName.of('Filter')) === PDFName.of('Standard') && d.has(PDFName.of('O')) && d.has(PDFName.of('U'));
    if (o instanceof PDFInvalidObject || type === PDFName.of('XRef') || type === PDFName.of('ObjStm') || isEncryptDict) doc.context.delete(ref);
  }
  return doc.save({ useObjectStreams: false });
}

type Algo = 'AES-256' | 'AES-128' | 'RC4-128' | 'RC4-40';
type Perms = { printing: boolean | 'lowResolution' | 'highResolution'; modifying: boolean; copying: boolean; annotating: boolean; fillingForms: boolean; contentAccessibility: boolean; documentAssembly: boolean };
export type EncInfo = { algorithm: Algo; permissions: Perms; allAllowed: boolean };

const ALL: Perms = { printing: 'highResolution', modifying: true, copying: true, annotating: true, fillingForms: true, contentAccessibility: true, documentAssembly: true };

/** 암호 PDF의 /Encrypt에서 암호 방식과 허용 권한(P)을 읽는다. 읽지 못하면 null. */
export async function readEncryption(original: Uint8Array): Promise<EncInfo | null> {
  try {
    const { PDFDocument, PDFDict, PDFName, PDFNumber } = await import('@cantoo/pdf-lib');
    const doc = await PDFDocument.load(original, { ignoreEncryption: true, updateMetadata: false }); // /Encrypt의 숫자 항목은 암호화되지 않는다
    const ref = doc.context.trailerInfo.Encrypt;
    const d = ref && doc.context.lookup(ref, PDFDict);
    if (!d) return null;
    const num = (k: string) => d.lookupMaybe(PDFName.of(k), PDFNumber)?.asNumber();
    const v = num('V') ?? 0, r = num('R') ?? 0, p = (num('P') ?? -1) | 0;
    let bits = num('Length') ?? 40;
    let algorithm: Algo;
    if (v >= 5) algorithm = 'AES-256';
    else if (v === 4) {
      const cf = d.lookupMaybe(PDFName.of('CF'), PDFDict);
      const std = cf?.lookupMaybe(PDFName.of('StdCF'), PDFDict);
      const cfm = std?.lookupMaybe(PDFName.of('CFM'), PDFName)?.asString();
      algorithm = cfm === '/AESV2' ? 'AES-128' : 'RC4-128';
    } else {
      if (v === 1) bits = 40;
      algorithm = bits <= 40 ? 'RC4-40' : 'RC4-128';
    }
    const has = (bit: number) => (p & bit) !== 0;
    const hi = r >= 3;
    const permissions: Perms = {
      printing: hi ? (has(2048) ? 'highResolution' : has(4) ? 'lowResolution' : false) : has(4),
      modifying: has(8), copying: has(16), annotating: has(32),
      fillingForms: hi ? has(256) : false, contentAccessibility: hi ? has(512) : false, documentAssembly: hi ? has(1024) : false,
    };
    const allAllowed = has(4) && has(8) && has(16) && has(32) && (!hi || (has(256) && has(512) && has(1024) && has(2048)));
    return { algorithm, permissions, allAllowed };
  } catch { return null; }
}

const randomPassword = () => Array.from(crypto.getRandomValues(new Uint8Array(24)), (b) => b.toString(16).padStart(2, '0')).join('');

/**
 * 평문 PDF를 다시 잠근다. 같은 사용자 암호, 원본(original)의 암호 방식·허용 권한(P)을 그대로 쓴다.
 * 권한이 제한된 문서는 소유자 암호를 새로 무작위로 정해(어디에도 남기지 않는다) 제한을 풀 수 없게 두고,
 * 제한이 없던 문서만 소유자 암호를 사용자 암호와 같이 둔다. 원본을 못 읽으면 예전처럼 AES-256·전체 허용.
 * 한계: 입력한 암호가 소유자 암호인지 라이브러리로 가를 수 없어 입력한 암호는 사용자 암호로 취급한다.
 */
export async function relockPdf(bytes: Uint8Array, password: string, original?: Uint8Array): Promise<Uint8Array> {
  const { PDFDocument } = await import('@cantoo/pdf-lib');
  const info = original ? await readEncryption(original) : null;
  const doc = await PDFDocument.load(bytes, { updateMetadata: false });
  doc.encrypt({
    userPassword: password,
    ownerPassword: info && !info.allAllowed ? randomPassword() : password,
    permissions: info ? info.permissions : ALL,
    algorithm: info?.algorithm ?? 'AES-256',
    allowWeakCryptography: info?.algorithm?.startsWith('RC4') ?? false,
  });
  return doc.save();
}
