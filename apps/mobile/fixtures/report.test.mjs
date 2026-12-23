// 문제 알리기 중 순수 부분(report-mail.ts)의 시험. 시트·Tauri 연결은 headless E2E가 본다.
// 사용: cd apps/mobile && node --test fixtures/report.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { reportMailto, reportMailBody, osFromUA, deviceFromUA } from '../src/report-mail.ts';

const base = {
  symptom: '모양이 달라요',
  note: '',
  version: '1.2.3',
  os: 'iOS 18.0',
  device: 'iPhone',
  doc: { kind: 'HWP', pages: 3 },
};

test('받는 사람과 제목', () => {
  const url = reportMailto(base);
  assert.ok(url.startsWith('mailto:service@rchemist.io?'), url);
  assert.ok(
    url.includes(`subject=${encodeURIComponent('[도어웨스트] 문제 알리기 - 모양이 달라요')}`),
    url,
  );
});

test('본문 규격: 빈 설명은 (없음), 증상이 들어간다', () => {
  const body = reportMailBody(base);
  assert.ok(body.includes('증상: 모양이 달라요'), body);
  assert.ok(body.includes('설명: (없음)'), body);
});

test('본문 규격: 쓴 설명은 그대로 들어간다', () => {
  const body = reportMailBody({ ...base, note: '표가 두 쪽으로 나뉘어요' });
  assert.ok(body.includes('설명: 표가 두 쪽으로 나뉘어요'), body);
});

test('문서가 없으면 (문서 없음)과 쪽 수 -', () => {
  const body = reportMailBody({ ...base, doc: null });
  assert.ok(body.includes('문서 형식: (문서 없음)'), body);
  assert.ok(body.includes('쪽 수: -'), body);
});

test('문서가 있으면 형식과 쪽 수', () => {
  const body = reportMailBody(base);
  assert.ok(body.includes('문서 형식: HWP'), body);
  assert.ok(body.includes('쪽 수: 3'), body);
});

test('파일 이름은 어디에도 나타나지 않는다', () => {
  const url = reportMailto(base);
  for (const ext of ['.hwp', '.hwpx', '.pdf', '.docx']) assert.ok(!url.includes(ext), url);
  // 본문은 규격 줄 그대로다. 파일 이름이 끼어들 자리가 없다.
  assert.equal(
    reportMailBody(base),
    [
      '증상: 모양이 달라요',
      '설명: (없음)',
      '',
      '앱 버전: 1.2.3',
      'OS: iOS 18.0',
      '기기: iPhone',
      '문서 형식: HWP',
      '쪽 수: 3',
      '',
      '문서 내용은 포함되지 않았어요.',
    ].join('\n'),
  );
});

test('mailto: 줄바꿈은 %0D%0A이고 본문 파라미터는 미리 보기와 같다', () => {
  const url = reportMailto(base);
  const bodyParam = url.split('&body=')[1];
  assert.ok(bodyParam.includes('%0D%0A'), bodyParam);
  // CRLF 쌍을 다 거둔 뒤에도 남는 LF는 없어야 한다(줄바꿈이 전부 CRLF).
  assert.ok(!bodyParam.replaceAll('%0D%0A', '').includes('%0A'), bodyParam);
  // 내용은 미리 보기 본문과 같고, 줄끝만 CRLF다.
  assert.equal(decodeURIComponent(bodyParam).replaceAll('\r\n', '\n'), reportMailBody(base));
});

test('Android UA: OS 버전과 모델', () => {
  const samsung =
    'Mozilla/5.0 (Linux; Android 15; SM-S928N Build/AP3A.240905.015) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.6723.73 Mobile Safari/537.36';
  assert.equal(osFromUA(samsung), 'Android 15');
  assert.equal(deviceFromUA(samsung), 'SM-S928N');
  const pixel =
    'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36';
  assert.equal(osFromUA(pixel), 'Android 14');
  assert.equal(deviceFromUA(pixel), 'Pixel 8');
});

test('iOS UA: OS 버전과 기기', () => {
  const iphone =
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (Version/18.0 Mobile/15E148 Safari/604.1)';
  assert.equal(osFromUA(iphone), 'iOS 18.0');
  assert.equal(deviceFromUA(iphone), 'iPhone');
  const ipad =
    'Mozilla/5.0 (iPad; CPU OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (Version/16.6 Mobile/15E148 Safari/604.1)';
  assert.equal(osFromUA(ipad), 'iOS 16.6');
  assert.equal(deviceFromUA(ipad), 'iPad');
});

test('모르는 UA는 알 수 없음', () => {
  assert.equal(osFromUA(''), '알 수 없음');
  assert.equal(deviceFromUA(''), '알 수 없음');
});
