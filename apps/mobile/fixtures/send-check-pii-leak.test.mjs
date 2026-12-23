// 보내기 전 점검 가림 사본(send-check.ts) 유출 시험: 가린 HWP·HWPX 사본의
// 모든 스트림/항목에 원문 번호가 남지 않아야 한다(결함 D4: PrvText 잔류).
// 번호는 모두 합성 값(검증 숫자만 맞춘 가짜 주민등록번호·계좌번호)이다.
// 사용: cd apps/mobile && node --test fixtures/send-check-pii-leak.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { inflateRawSync } from 'node:zlib';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const app = join(here, '..');

// 엔진은 글자 폭을 호스트에 묻는다. 시험에는 대략값이면 된다(한글 1em, 그 밖 0.55em).
globalThis.measureTextWidth = (font, text) => {
  const px = Number(/(\d+(?:\.\d+)?)px/.exec(font)?.[1] ?? 16);
  let w = 0;
  for (const ch of text) w += /[ㄱ-㆏가-힯一-鿿□☑]/.test(ch) ? px : px * 0.55;
  return w;
};

const rh = await import(join(app, 'vendor/rhwp-core/rhwp.js'));
await rh.default({ module_or_path: readFileSync(join(app, 'vendor/rhwp-core/rhwp_bg.wasm')) });
const { maskedHwpBytes, hwpPlainText } = await import(join(app, 'src/send-check.ts'));
const { CFB } = await import('xlsx');
const fflate = await import('fflate');

// 합성 번호(가짜): 주민등록번호(검증 숫자 일치) + 계좌번호(국민은행 문맥).
const RRN = '900101-1234568';
const ACCOUNT = '123456-01-123456';
const NEEDLES = [RRN, RRN.replace(/\D/g, ''), ACCOUNT, ACCOUNT.replace(/\D/g, '')];

/** 한 버퍼에서 원문 번호 흔적을 찾는다(원시·풀린 압축·UTF-16LE 해석). */
function scanBuffer(buf, label, hits) {
  const b = Buffer.from(buf);
  for (const n of NEEDLES) {
    if (b.includes(Buffer.from(n, 'utf8'))) hits.push(`${label}: 바이트에 ${n}`);
    if (b.toString('utf16le').includes(n)) hits.push(`${label}: UTF-16LE에 ${n}`);
  }
  try {
    const out = inflateRawSync(b);
    for (const n of NEEDLES) {
      if (out.includes(Buffer.from(n, 'utf8'))) hits.push(`${label}: 압축 해제한 바이트에 ${n}`);
      if (out.toString('utf16le').includes(n)) hits.push(`${label}: 압축 해제한 UTF-16LE에 ${n}`);
    }
  } catch { /* raw deflate가 아니면 건너뛴다 */ }
}

/** HWP(OLE) 바이트의 모든 스트림을 훑는다. {이름: 바이트} 목록을 돌려준다. */
function oleStreams(bytes) {
  const cfb = CFB.read(bytes, { type: 'array' });
  const out = [];
  for (const p of cfb.FullPaths ?? []) {
    const e = CFB.find(cfb, p);
    if (!e?.content?.length) continue;
    out.push([p, Buffer.from(e.content)]);
  }
  return out;
}

/** HWPX·ZIP 바이트의 모든 항목을 훑는다. */
function zipEntries(bytes) {
  return Object.entries(fflate.unzipSync(bytes)).map(([n, b]) => [n, Buffer.from(b)]);
}

function leakScan(named) {
  const hits = [];
  for (const [name, bytes] of named) scanBuffer(bytes, name, hits);
  return hits;
}

/** 한컴식 HWPX 합성: 미리보기 칸에 원문 번호가 든 본문 발췌(실제 수신 파일 모양). */
function realisticHwpx() {
  const d = new rh.HwpDocument(new Uint8Array(readFileSync(join(here, 'pii-form.hwp'))));
  try {
    const z = fflate.unzipSync(d.exportHwpx());
    z['Preview/PrvText.txt'] = fflate.strToU8(
      '환급 신청서 (합성 시험 문서)\r\n보호자 주민등록번호: 900101-1234568\r\n환급 계좌: 국민은행 계좌 123456-01-123456\r\n',
    );
    return Buffer.from(fflate.zipSync(z));
  } finally { d.free(); }
}

const hwpBytes = () => new Uint8Array(readFileSync(join(here, 'pii-form.hwp')));

test('HWP: 가린 사본의 모든 OLE 스트림에 원문 번호가 없다', () => {
  const masked = maskedHwpBytes(hwpBytes(), 'HWP', rh.HwpDocument);
  assert.ok(masked, '가림에 실패하면 보내지 않아야 한다 — null이어야 하지 않다');
  const streams = oleStreams(Buffer.from(masked));
  assert.ok(streams.some(([n]) => /Section0/.test(n)), '본문 Section0이 있어야 한다');
  const hits = leakScan(streams);
  assert.deepEqual(hits, [], `원문 번호 잔류:\n${hits.join('\n')}`);
  // 본문은 가려져 있어야 한다(양성 확인: 다시 열어 읽은 글자에 가린 모양이 있고 원문은 없음).
  const reopened = new rh.HwpDocument(masked);
  try {
    const text = hwpPlainText(reopened);
    assert.ok(!text.includes(RRN) && !text.includes(ACCOUNT), '다시 읽은 본문에 원문이 없어야 한다');
    assert.ok(text.includes('******'), '다시 읽은 본문에 가린 별표가 있어야 한다');
  } finally { reopened.free(); }
});

test('HWPX: 가린 사본의 모든 ZIP 항목에 원문 번호가 없다', () => {
  const masked = maskedHwpBytes(new Uint8Array(realisticHwpx()), 'HWPX', rh.HwpDocument);
  assert.ok(masked, '가림에 실패하면 보내지 않아야 한다 — null이어야 하지 않다');
  const entries = zipEntries(Buffer.from(masked));
  assert.ok(entries.some(([n]) => /section0\.xml/.test(n)), '본문 section0.xml이 있어야 한다');
  const hits = leakScan(entries);
  assert.deepEqual(hits, [], `원문 번호 잔류:\n${hits.join('\n')}`);
  const section = entries.find(([n]) => /section0\.xml/.test(n))[1];
  assert.ok(section.toString('utf8').includes('******'), '본문에 가린 별표가 있어야 한다');
});

test('HWPX→HWP: 가린 사본의 모든 OLE 스트림에 원문 번호가 없다', () => {
  const masked = maskedHwpBytes(new Uint8Array(realisticHwpx()), 'HWP', rh.HwpDocument);
  assert.ok(masked, '가림에 실패하면 보내지 않아야 한다 — null이어야 하지 않다');
  const hits = leakScan(oleStreams(Buffer.from(masked)));
  assert.deepEqual(hits, [], `원문 번호 잔류:\n${hits.join('\n')}`);
});

test('미리보기 그림: 가린 사본에 원문 시절 그림이 남지 않는다', () => {
  const maskedHwp = maskedHwpBytes(hwpBytes(), 'HWP', rh.HwpDocument);
  assert.ok(maskedHwp);
  const prv = oleStreams(Buffer.from(maskedHwp)).find(([n]) => /PrvImage/.test(n));
  assert.equal(prv, undefined, '가린 HWP 사본에는 미리보기 그림이 없어야 한다');
  const maskedHwpx = maskedHwpBytes(new Uint8Array(realisticHwpx()), 'HWPX', rh.HwpDocument);
  assert.ok(maskedHwpx);
  const png = zipEntries(Buffer.from(maskedHwpx)).find(([n]) => /PrvImage\.png/.test(n));
  assert.ok(png, 'HWPX 자리표시자 그림은 있어야 한다');
  assert.ok(png[1].length <= 100, `HWPX 미리보기 그림은 자리표시자여야 한다(실측 ${png[1].length}B)`);
});
