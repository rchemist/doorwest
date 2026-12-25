// 보내기 시트(send-sheet.ts)의 형식 줄·고정 보내기 단추 규칙. 누르는 흐름은 fixtures/e2e-tools.mjs가 본다.
// 사용: cd apps/mobile && node --test fixtures/send-sheet.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const { sendSheetModel, sendSheetHtml, stepSendFormat } = await import(join(app, 'src/send-sheet.ts'));

const picks = (html) => [...html.matchAll(/data-act="(orig|other|pdf)"/g)].map((m) => m[1]);
const sends = (html) => [...html.matchAll(/data-send="(orig|other|pdf)"/g)].map((m) => m[1]);

test('HWPX: 받은 그대로가 기본이고 PDF 줄도 있다', () => {
  const m = sendSheetModel('HWPX', 0);
  assert.equal(m.first, 'orig');
  assert.deepEqual(m.formats.map((f) => f.fmt), ['orig', 'other', 'pdf']);
  assert.match(m.formats[0].title, /^받은 그대로 \(HWPX\)$/);
  assert.equal(m.showPrint, true);
});

test('PDF 원본: 형식 줄 없이 PDF 한 줄', () => {
  const m = sendSheetModel('PDF', 0);
  assert.deepEqual(m.formats.map((f) => [f.fmt, f.title]), [['orig', 'PDF']]);
});

test('사본을 붙였으면 받은 그대로 줄과 인쇄 줄이 없다', () => {
  const m = sendSheetModel('HWP', 2);
  assert.deepEqual(m.formats.map((f) => f.fmt), ['pdf']);
  assert.equal(m.showPrint, false);
  assert.match(m.formats[0].sub, /사본 2장/);
});

test('글자만 보는 문서(DOC·PPT)는 PDF 줄에 글자만 담긴다는 말을 쓴다', () => {
  assert.match(sendSheetModel('DOC', 0, true).formats[1].sub, /글자만 담긴 PDF/);
  assert.match(sendSheetModel('HWP', 0, false).formats.at(-1).sub, /모양이 그대로/);
});

test('HTML: 보내기 단추가 시트 아래(sheet-foot)에 있고 형식 줄마다 바로 보내기가 있다', () => {
  const html = sendSheetHtml(sendSheetModel('HWPX', 0), '<b>이름</b>.hwpx');
  assert.match(html, /<h2>보내기<\/h2>/);
  // 아래 보내기: 누르는 횟수 1(고른 형식). 형식 줄의 보내기: 그 형식을 누르는 횟수 1.
  assert.match(html, /<div class="sheet-foot">\s*<button[^>]*class="cap primary send-go" data-act="send">보내기<\/button>/);
  assert.deepEqual(sends(html), ['orig', 'other', 'pdf']);
  // 보내기 단추 뒤(시트 본문)에는 다른 누르는 것이 없다 — 단추가 밀려 내려가지 않는다.
  const foot = html.slice(html.indexOf('<div class="sheet-foot">'));
  assert.ok(!/data-send/.test(foot), '형식 줄의 보내기는 sheet-body 안');
  assert.match(foot, /data-act="print">[^<]*<span>인쇄<\/span>/);
  assert.match(html, /role="radiogroup"/);
  assert.match(html, /role="radio" aria-checked="true"[^>]*data-fmt="orig"/);
  assert.match(html, /role="radio" aria-checked="false"[^>]*data-fmt="pdf"/);
});

test('HTML: 사본이 있으면 인쇄 줄과 받은 그대로 보내기가 없다', () => {
  const html = sendSheetHtml(sendSheetModel('HWPX', 1), 'a.hwpx');
  assert.doesNotMatch(html, /data-act="print"/);
  assert.deepEqual(picks(html), ['pdf']);
  assert.deepEqual(sends(html), ['pdf']);
});

test('HTML: 파일 이름은 글자로만 들어간다(HTML 묶음 주입 없음)', () => {
  const html = sendSheetHtml(sendSheetModel('HWPX', 0), '"><img src=x onerror=alert(1)>');
  assert.doesNotMatch(html, /<img src=x/);
  assert.match(html, /id="send-name"[^>]*value="&quot;&gt;&lt;img src=x onerror=alert\(1\)&gt;"/);
});

test('HWP·HWPX는 상대 형식으로 바꿔 보낼 수 있고, 다른 문서·사본을 붙인 때는 없다', () => {
  const title = (ex, copies = 0) => sendSheetModel(ex, copies).formats.find((f) => f.fmt === 'other')?.title;
  assert.equal(title('HWP'), 'HWPX 파일로');
  assert.equal(title('HWPX'), 'HWP 파일로');
  assert.equal(title('DOCX'), undefined);
  assert.equal(title('PDF'), undefined);
  assert.equal(title('HWP', 1), undefined);
});

test('화살표 키: 형식 사이를 오간다, 형식이 하나면 그대로', () => {
  const two = sendSheetModel('HWPX', 0);
  assert.equal(stepSendFormat(two, 'orig', 'ArrowDown'), 'other');
  assert.equal(stepSendFormat(two, 'other', 'ArrowDown'), 'pdf');
  assert.equal(stepSendFormat(two, 'pdf', 'ArrowUp'), 'other');
  assert.equal(stepSendFormat(two, 'pdf', 'ArrowDown'), 'orig');
  assert.equal(stepSendFormat(two, 'orig', 'Enter'), null);
  assert.equal(stepSendFormat(sendSheetModel('HWPX', 1), 'pdf', 'ArrowDown'), null);
});
