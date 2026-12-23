// 보내기 전 점검 찾기 엔진(pii-find.ts) 시험. 번호는 모두 가짜(검증 숫자만 맞춘 합성 값)다.
// 사용: cd apps/mobile && node --test fixtures/pii-find.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { findPii, maskPii, maskText, rrnChecksum } = await import(join(app, 'src/pii-find.ts'));
const kinds = (t) => findPii(t).map((f) => `${f.kind}:${f.text}`);

test('주민등록번호: 검증 숫자가 맞는 합성 값을 찾는다', () => {
  assert.ok(rrnChecksum('9001011234568'));
  assert.deepEqual(kinds('주민번호 900101-1234568 입니다'), ['rrn:900101-1234568']);
  assert.deepEqual(kinds('9001011234568'), ['rrn:9001011234568']);
});

test('주민등록번호: 검증 숫자가 틀리거나 없는 날짜는 거른다', () => {
  assert.deepEqual(kinds('900101-1234567'), []); // 검증 숫자 틀림
  assert.deepEqual(kinds('901301-1234568'), []); // 13월
  assert.deepEqual(kinds('900230-1234568'), []); // 2월 30일
  assert.deepEqual(kinds('29001011234568'), []); // 더 긴 숫자의 일부
});

test('외국인등록번호: 뒷자리 5~8은 생년월일만 본다', () => {
  assert.deepEqual(kinds('외국인등록번호 950315-5123456'), ['frn:950315-5123456']);
  assert.deepEqual(kinds('950231-5123456'), []);
});

test('계좌번호: 은행·계좌 말 근처에서만', () => {
  assert.deepEqual(kinds('국민은행 123456-04-123456'), ['account:123456-04-123456']);
  assert.deepEqual(kinds('입금 계좌: 110-123-456789'), ['account:110-123-456789']);
  assert.deepEqual(kinds('신한 1101234567890'), ['account:1101234567890']);
  assert.deepEqual(kinds('관리번호 123456-04-123456'), []); // 근거 말이 없다
});

test('전화번호·날짜는 계좌로 보지 않는다', () => {
  assert.deepEqual(kinds('계좌 문의 010-1234-5678'), []);
  assert.deepEqual(kinds('입금 02-123-4567'), []);
  assert.deepEqual(kinds('입금일 2026-12-05'), []);
});

test('주민번호가 계좌로 또 잡히지 않는다', () => {
  assert.deepEqual(kinds('계좌 입금자 9001011234568'), ['rrn:9001011234568']);
});

test('여권번호: "여권" 근처의 문자+숫자', () => {
  assert.deepEqual(kinds('여권번호 M12345678'), ['passport:M12345678']);
  assert.deepEqual(kinds('여권 M123A4567'), ['passport:M123A4567']);
  assert.deepEqual(kinds('모델 M12345678'), []);
});

test('중국 居民身份证: 검증 숫자+생년월일이 맞으면 문맥 없이', () => {
  assert.deepEqual(kinds('身份证 110105199001011232'), ['nid:110105199001011232']);
  assert.deepEqual(kinds('110105199001011232'), ['nid:110105199001011232']); // 문맥 없어도 잡는다
  assert.deepEqual(kinds('110105199001011233'), []); // 검증 숫자 틀림
  assert.deepEqual(kinds('110105199013011232'), []); // 13월
});

test('대만 身分證: 검증 숫자 확인', () => {
  assert.deepEqual(kinds('A123456789'), ['nid:A123456789']);
  assert.deepEqual(kinds('B234567894'), ['nid:B234567894']);
  assert.deepEqual(kinds('A123456788'), []); // 검증 숫자 틀림
});

test('스페인 DNI·NIE: mod 23 글자 확인', () => {
  assert.deepEqual(kinds('12345678Z'), ['nid:12345678Z']);
  assert.deepEqual(kinds('X1234567L'), ['nid:X1234567L']); // 유효한 NIE라 문맥 없이 잡힌다
  assert.deepEqual(kinds('Y7654321G'), ['nid:Y7654321G']);
  assert.deepEqual(kinds('12345678A'), []); // 글자 틀림
});

test('브라질 CPF: 점·줄표 꼴만, 두 검증 숫자', () => {
  assert.deepEqual(kinds('CPF 111.444.777-35'), ['nid:111.444.777-35']);
  assert.deepEqual(kinds('111.444.777-36'), []); // 검증 숫자 틀림
  assert.deepEqual(kinds('111.111.111-11'), []); // 같은 숫자 11개 거부
  assert.deepEqual(kinds('11144477735'), []); // 구분 기호 없는 꼴은 안 잡는다
});

test('IBAN: 나라별 길이 + mod 97, 문맥 없이 계좌로', () => {
  assert.deepEqual(kinds('DE89 3704 0044 0532 0130 00'), ['account:DE89 3704 0044 0532 0130 00']);
  assert.deepEqual(kinds('FR14 2004 1010 0505 0001 3M02 606'), ['account:FR14 2004 1010 0505 0001 3M02 606']);
  assert.deepEqual(kinds('DE89370400440532013000'), ['account:DE89370400440532013000']);
  assert.deepEqual(kinds('DE89 3704 0044 0532 0130 01'), []); // mod 97 틀림
  assert.deepEqual(kinds('DE89 3704 0044 0532 0130'), []); // 길이 틀림(DE는 22자)
  assert.deepEqual(kinds('XX89 3704 0044 0532 0130 00'), []); // 모르는 나라
});

test('미국 SSN: 문맥이 있을 때만, 금지 구간 제외', () => {
  assert.deepEqual(kinds('SSN 078-05-1120'), ['nid:078-05-1120']);
  assert.deepEqual(kinds('Social Security 078-05-1120'), ['nid:078-05-1120']);
  assert.deepEqual(kinds('Tel: 555-12-3456'), []); // 문맥 없음
  assert.deepEqual(kinds('SSN 000-12-3456'), []);
  assert.deepEqual(kinds('SSN 666-12-3456'), []);
  assert.deepEqual(kinds('SSN 900-12-3456'), []);
  assert.deepEqual(kinds('SSN 078-00-1120'), []);
  assert.deepEqual(kinds('SSN 078-05-0000'), []);
});

test('일본 マイナンバー: 검증 숫자 + 문맥', () => {
  assert.deepEqual(kinds('マイナンバー 1234-5678-9018'), ['nid:1234-5678-9018']);
  assert.deepEqual(kinds('個人番号 123456789018'), ['nid:123456789018']);
  assert.deepEqual(kinds('マイナンバー 1234-5678-9019'), []); // 검증 숫자 틀림
  assert.deepEqual(kinds('1234-5678-9018'), []); // 문맥 없음
});

test('베트남 CCCD: 12자리 + 문맥', () => {
  assert.deepEqual(kinds('CCCD 123456789012'), ['nid:123456789012']);
  assert.deepEqual(kinds('số định danh 987654321098'), ['nid:987654321098']);
  assert.deepEqual(kinds('Order No. 123456789012'), []); // 문맥 없음
});

test('프랑스 NIR: 키 + 문맥', () => {
  assert.deepEqual(kinds('NIR 1 84 05 12 123 456 77'), ['nid:1 84 05 12 123 456 77']);
  assert.deepEqual(kinds('n° SS 2 93 07 12 345 678 11'), ['nid:2 93 07 12 345 678 11']);
  assert.deepEqual(kinds('NIR 1 84 05 12 123 456 78'), []); // 키 틀림
  assert.deepEqual(kinds('1 84 05 12 123 456 77'), []); // 문맥 없음
});

test('독일 Steuer-ID: MOD 11,10 + 문맥', () => {
  assert.deepEqual(kinds('Steuer-ID 12345678903'), ['nid:12345678903']);
  assert.deepEqual(kinds('Steuer-ID 12345678904'), []); // 검증 숫자 틀림
  assert.deepEqual(kinds('12345678903'), []); // 문맥 없음
});

test('다른 나라 여권: 앞 30자 안에 그 나라 말', () => {
  assert.deepEqual(kinds('passport X9876543'), ['passport:X9876543']);
  assert.deepEqual(kinds('passport AB1234567'), ['passport:AB1234567']);
  assert.deepEqual(kinds('Q1234567L'), []); // 여권 모양이지만 문맥 없음
  assert.deepEqual(kinds('여권 Q1234567L'), []); // 한국 "여권"은 일반 꼴에 안 쓴다
  assert.deepEqual(kinds('ISBN 978-3-16-148410-0'), []);
});

test('오탐 금지: 날짜·우편번호·문서번호', () => {
  assert.deepEqual(kinds('Invoice 2026-11-24'), []);
  assert.deepEqual(kinds('PLZ 10115'), []);
});

test('다른 나라 계좌 문맥 말', () => {
  assert.deepEqual(kinds('Please transfer to account 110-123-456789'), ['account:110-123-456789']);
  assert.deepEqual(kinds('Konto 1101234567890'), ['account:1101234567890']);
});

test('같은 자리는 한 번만(검증 번호가 우선)', () => {
  assert.deepEqual(kinds('passport X1234567L'), ['nid:X1234567L']); // NIE가 여권보다 먼저 차지
});

test('nid·IBAN 가린 모양: 끝 4자만 남긴다', () => {
  const [cn, ssn, tw] = findPii('身份证 110105199001011232 / SSN 078-05-1120 / A123456789');
  assert.equal(maskPii(cn), '**************1232');
  assert.equal(maskPii(ssn), '***-**-1120');
  assert.equal(maskPii(tw), '******6789');
  const [iban] = findPii('DE89 3704 0044 0532 0130 00');
  assert.equal(iban.kind, 'account');
  assert.equal(maskPii(iban), '**** **** **** **** **30 00');
});

test('가린 모양: 자릿수와 구분 기호를 지키고 뒷자리를 가린다', () => {
  const [a, b, c] = findPii('주민 900101-1234568 / 국민 123456-04-123456 / 여권 M12345678');
  assert.equal(maskPii(a), '900101-1******');
  assert.equal(maskPii(b), '******-**-**3456');
  assert.equal(maskPii(c), 'M********');
  assert.equal(maskText('주민 900101-1234568 끝'), '주민 900101-1****** 끝');
  assert.equal(maskText('없음'), '없음');
});
