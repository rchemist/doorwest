// 전자 서명 감지. 합성 문서만 만든다(서명 값은 가짜이고 검증 대상이 아니다).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { PDFDocument, PDFHexString, PDFName, PDFNumber, PDFString } from 'pdf-lib';

const { hasByteRange, hasDigitalSignature } = await import('../src/pdf-signed.ts');

/** 서명 칸 하나가 든 문서. value가 false면 빈 서명 칸이다. */
async function make({ value = true, byteRange = true, objectStreams = false } = {}) {
  const doc = await PDFDocument.create();
  const page = doc.addPage([200, 200]);
  const ctx = doc.context;
  const field = ctx.obj({ Type: 'Annot', Subtype: 'Widget', FT: 'Sig', Rect: [10, 10, 100, 40], P: page.ref });
  field.set(PDFName.of('T'), PDFString.of('Signature1'));
  if (value) {
    const sig = ctx.obj({ Type: 'Sig', Filter: 'Adobe.PPKLite', SubFilter: 'adbe.pkcs7.detached' });
    sig.set(PDFName.of('Contents'), PDFHexString.of('00'.repeat(32)));
    if (byteRange) sig.set(PDFName.of('ByteRange'), ctx.obj([0, 10, 80, 20].map((n) => PDFNumber.of(n))));
    field.set(PDFName.of('V'), ctx.register(sig));
  }
  const ref = ctx.register(field);
  page.node.set(PDFName.of('Annots'), ctx.obj([ref]));
  doc.catalog.set(PDFName.of('AcroForm'), ctx.obj({ Fields: [ref], SigFlags: 3 }));
  return doc.save({ useObjectStreams: objectStreams, updateFieldAppearances: false });
}

test('a signed PDF is detected', async () => {
  const bytes = await make();
  assert.equal(hasByteRange(bytes), true);
  assert.equal(await hasDigitalSignature(bytes), true);
});

test('a filled Sig field inside object streams is detected without ByteRange', async () => {
  const bytes = await make({ byteRange: false, objectStreams: true });
  assert.equal(hasByteRange(bytes), false);
  assert.equal(await hasDigitalSignature(bytes), true);
});

test('an empty signature field and a plain PDF are not signed', async () => {
  assert.equal(await hasDigitalSignature(await make({ value: false })), false);
  const plain = await PDFDocument.create();
  plain.addPage().drawText('/ByteRange is only a word here');
  assert.equal(await hasDigitalSignature(await plain.save()), false);
});
