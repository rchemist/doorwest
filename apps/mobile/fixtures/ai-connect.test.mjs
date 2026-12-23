// AI 연결 순수 함수·어댑터 시험. 키·문서는 합성 값만 쓴다.
// 사용: cd apps/mobile && node --test fixtures/ai-connect.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = join(dirname(fileURLToPath(import.meta.url)), '..');
const C = await import(join(app, 'src/ai-client.ts'));

const RAW = '안내문 주민번호 900101-1234568 끝 국민은행 계좌 123456-04-123456 문의 010-1234-5678';

test('제공자 다섯 개가 정해진 형식·주소·키 규칙을 가진다(https만)', () => {
  assert.deepEqual(C.AI_PRESETS.map((p) => p.id), ['claude', 'openai', 'gemini', 'openrouter', 'custom']);
  const byId = new Map(C.AI_PRESETS.map((p) => [p.id, p]));
  assert.equal(byId.get('claude').format, 'anthropic');
  for (const id of ['openai', 'gemini', 'openrouter']) assert.equal(byId.get(id).format, 'openai');
  assert.equal(byId.get('custom').format, 'openai'); // 기본값, 저장 때 고른다
  for (const p of C.AI_PRESETS) {
    if (p.baseUrl) assert.ok(p.baseUrl.startsWith('https://'), `${p.id}는 https만`);
  }
  assert.equal(byId.get('custom').baseUrl, '');
  assert.equal(byId.get('claude').keyRequired, true);
  assert.equal(byId.get('custom').keyRequired, false);
  assert.equal(byId.get('custom').baseEditable, true);
  assert.equal(byId.get('openai').baseEditable, false);
});

test('보낼 글 한 변수는 질문+가린 글, 원문 번호가 없다', () => {
  const q = '이 문서의 기한과 준비물을 알려 줘.';
  const s = C.buildAiSendText(q, RAW);
  assert.ok(s.text.startsWith(q + '\n---\n'));
  assert.ok(!s.text.includes('900101-1234568'));
  assert.ok(s.text.includes('010-1234-5678'), '전화번호는 그대로');
  assert.equal(s.count, 2);
  const sum = C.buildAiSendText(null, RAW);
  assert.ok(!sum.text.includes('---'), '요약은 질문 머리 없이 본문만');
  assert.ok(!sum.text.includes('900101-1234568'));
});

test('프롬프트는 화면 언어로 답하게 하고 요약 분량은 원문 길이를 따른다', () => {
  const sys = C.aiSummarySystem('ko');
  assert.ok(sys.includes('Korean'), '시스템 문장에 UI 언어 이름');
  assert.ok(/three lines/i.test(sys), '짧은 문서는 세 줄');
  assert.ok(/deadline/i.test(sys), '기한');
  const long = C.aiSummarySystem('ko', 50000);
  assert.ok(!/three lines/i.test(long), '긴 문서는 세 줄이 아니다');
  assert.ok(/sections/i.test(long) && /15 to 25/.test(long), '긴 문서는 절별 요점');
  const plans = [1000, 5000, 20000, 80000].map((n) => C.aiSummaryPlan(n));
  assert.deepEqual(plans.map((p) => p.tier), [1, 2, 3, 4]);
  for (let i = 1; i < plans.length; i++) assert.ok(plans[i].maxTokens > plans[i - 1].maxTokens, '길수록 답 상한이 크다');
  assert.equal(plans[0].maxTokens, C.AI_MAX_TOKENS, '짧은 문서는 예전과 같은 상한');
  const big = 'ㄱ'.repeat(C.AI_SUMMARY_LIMIT + 10);
  assert.ok(C.buildAiSendText(null, big, C.AI_SUMMARY_LIMIT).text.length > 30000, '요약은 넘기기 한도(3만 자)보다 넓게 보낸다');
  assert.ok(C.buildAiSendText(null, big).text.length < 31000, '넘기기 기본 한도는 그대로');
  const ask = C.aiAskSystem('ja');
  assert.ok(ask.includes('Japanese'));
});

test('종류별 토스트가 서로 다르다', () => {
  const msgs = ['auth', 'rate', 'network', 'http', 'config'].map((k) => C.aiErrorMessage(k));
  assert.equal(new Set(msgs.slice(0, 4)).size, 4, 'auth·rate·network·http/generic 네 가지');
  assert.equal(msgs[3], msgs[4], 'http·config는 같은 한 줄');
});

test('어댑터: 저장은 한 번만 키를 넘기고, 읽는 길은 hasKey뿐이다', async () => {
  const seen = [];
  let store = null;
  C.setAiNativeForTest({
    save: async (input) => { seen.push(input); store = { ...input }; delete store.key; },
    config: async () => (store ? { ...store, hasKey: true } : null),
    clear: async () => { store = null; },
    models: async () => ({ ok: true, models: ['mock-a', 'mock-b'] }),
    chat: async (req) => ({ ok: true, text: `echo:${req.messages[0].content.length}` }),
  });
  try {
    assert.equal(await C.aiIsConnected(), false);
    await C.aiSave({ provider: 'openai', format: 'openai', baseUrl: 'https://api.openai.com/v1', model: 'mock-a', key: 'sk-합성키' });
    assert.equal(seen.length, 1);
    assert.equal(seen[0].key, 'sk-합성키');
    await C.aiSave({ provider: 'openai', format: 'openai', baseUrl: 'https://api.openai.com/v1', model: 'mock-b' });
    assert.equal(seen.length, 2);
    assert.ok(!('key' in seen[1]), 'key 없으면 넘기지 않는다(기존 키 유지)');
    const cfg = await C.aiConfig();
    assert.ok(cfg && !('key' in cfg), 'aiConfig에 키가 없어야 한다');
    assert.equal(cfg.hasKey, true);
    assert.equal(await C.aiIsConnected(), true);
    // 대화 요청은 {system, messages, maxTokens}만 넘긴다(주소·키 없음)
    const sent = [];
    C.setAiNativeForTest({
      save: async () => {},
      config: async () => null,
      clear: async () => {},
      models: async () => ({ ok: true, models: [] }),
      chat: async (req) => { sent.push(req); return { ok: true, text: 'ok' }; },
    });
    const r = await C.aiChat({ system: 'sys', messages: [{ role: 'user', content: '본문' }] });
    assert.equal(r.ok, true);
    assert.deepEqual(Object.keys(sent[0]).sort(), ['maxTokens', 'messages', 'system']);
    assert.equal(JSON.stringify(sent[0]).includes('sk-'), false, '대화에 키가 섞이지 않는다');
  } finally {
    C.setAiNativeForTest(null);
  }
});

test('연결됨 판정: 모델이 빈 반쪽 저장은 연결이 아니다', async () => {
  C.setAiNativeForTest({
    save: async () => {}, clear: async () => {}, models: async () => ({ ok: true, models: [] }), chat: async () => ({ ok: true, text: '' }),
    config: async () => ({ provider: 'openai', format: 'openai', baseUrl: 'https://api.openai.com/v1', model: '', hasKey: true }),
  });
  try {
    assert.equal(await C.aiIsConnected(), false);
  } finally {
    C.setAiNativeForTest(null);
  }
});

test('연결 확인은 저장하지 않는다: 틀린 키로 시험해도 저장된 연결이 그대로다', async () => {
  const saved = { provider: 'openai', format: 'openai', baseUrl: 'https://api.openai.com/v1', model: 'mock-a', hasKey: true };
  let store = { ...saved };
  const calls = [];
  C.setAiNativeForTest({
    save: async (input) => { calls.push(['save', input]); store = { ...input, hasKey: true }; },
    config: async () => store,
    clear: async () => { store = null; },
    models: async () => ({ ok: true, models: [] }),
    testModels: async (input) => { calls.push(['test', input]); return { ok: false, error: { kind: 'auth', status: 401 } }; },
    chat: async () => ({ ok: true, text: '' }),
  });
  try {
    const r = await C.aiTestModels({ format: 'openai', baseUrl: 'https://other.example.com/v1', key: 'sk-wrong' });
    assert.equal(r.ok, false);
    assert.equal(r.error.kind, 'auth');
    assert.deepEqual(calls.map((c) => c[0]), ['test']); // save는 불리지 않았다
    assert.deepEqual(await C.aiConfig(), { ...saved, hasKey: true }); // 저장된 묶음 그대로
  } finally {
    C.setAiNativeForTest(null);
  }
});

test('Android 전송: id 첫 인수·객체 콜백·같은 봉투 파서', async () => {
  const calls = [];
  const g = globalThis;
  const answer = (id, obj) => setTimeout(() => g.window.__dwAi(id, obj), 0);
  g.window = {
    DoorWestAi: {
      aiSave: (id, provider, format, baseUrl, model, key) => { calls.push(['aiSave', id, provider, format, baseUrl, model, key]); answer(id, { ok: true }); return true; },
      aiConfig: (id) => { calls.push(['aiConfig', id]); answer(id, { ok: true, config: { provider: 'openai', format: 'openai', baseUrl: 'https://x', model: 'm', hasKey: true } }); return true; },
      aiClear: (id) => { calls.push(['aiClear', id]); answer(id, { ok: true }); return true; },
      aiModels: (id) => { calls.push(['aiModels', id]); answer(id, { ok: true, models: ['a'] }); return true; },
      aiChat: (id, system, messagesJson, maxTokens) => { calls.push(['aiChat', id, system, messagesJson, maxTokens]); answer(id, { ok: true, text: 'hi' }); return true; },
    },
  };
  C.setAiNativeForTest(null);
  try {
    await C.aiSave({ provider: 'openai', format: 'openai', baseUrl: 'https://x', model: '', key: 'k' });
    assert.deepEqual(calls[0].slice(2), ['openai', 'openai', 'https://x', '', 'k']);
    const cfg = await C.aiConfig();
    assert.deepEqual(cfg, { provider: 'openai', format: 'openai', baseUrl: 'https://x', model: 'm', hasKey: true });
    assert.deepEqual(await C.aiModels(), { ok: true, models: ['a'] });
    assert.deepEqual(await C.aiChat({ system: 'sys', messages: [{ role: 'user', content: 'hi' }] }), { ok: true, text: 'hi' });
    const chatArgs = calls.find((c) => c[0] === 'aiChat');
    assert.equal(typeof chatArgs[3], 'string', 'messagesJson은 문자열');
    assert.deepEqual(JSON.parse(chatArgs[3]), [{ role: 'user', content: 'hi' }]);
    const ids = calls.map((c) => c[1]);
    assert.ok(ids.every((v, i) => v === ids[0] + i), 'id는 1씩 증가');
  } finally {
    delete g.window;
    C.setAiNativeForTest(null);
  }
});

test('어댑터: 오류는 종류만 남는다', async () => {
  C.setAiNativeForTest({
    save: async () => { throw { kind: 'auth' }; },
    config: async () => null,
    clear: async () => {},
    models: async () => ({ ok: false, error: { kind: 'rate', status: 429 } }),
    chat: async () => ({ ok: false, error: { kind: 'network' } }),
  });
  try {
    await assert.rejects(C.aiSave({ provider: 'x', format: 'openai', baseUrl: 'https://x', model: 'm' }), (e) => e.kind === 'auth');
    assert.deepEqual(await C.aiModels(), { ok: false, error: { kind: 'rate', status: 429 } });
    assert.deepEqual(await C.aiChat({ messages: [{ role: 'user', content: 'a' }] }), { ok: false, error: { kind: 'network' } });
  } finally {
    C.setAiNativeForTest(null);
  }
});

test('첨부 오류: 종류·문구·폴백', () => {
  assert.equal(C.aiKindOf({ kind: 'file_unsupported' }), 'file_unsupported');
  assert.equal(C.aiKindOf({ kind: 'file_too_big' }), 'file_too_big');
  assert.equal(C.aiKindOf({ kind: 'nope' }), 'http');
  assert.equal(C.aiErrorMessage('file_unsupported'), '이 모델은 파일을 받지 못해요. 글로 보내 보세요');
  assert.equal(C.aiErrorMessage('file_too_big'), '파일이 너무 커요. 글로 보내 보세요');
  for (const k of ['file_unsupported', 'file_too_big', 'network']) assert.ok(C.aiCanFallbackToText(k), k);
  for (const k of ['auth', 'rate', 'http', 'config']) assert.ok(!C.aiCanFallbackToText(k), k);
});

test('첨부: 어댑터가 attachment를 네이티브에 그대로 넘긴다', async () => {
  const seen = [];
  C.setAiNativeForTest({
    save: async () => {},
    config: async () => null,
    clear: async () => {},
    models: async () => ({ ok: true, models: [] }),
    chat: async (req) => { seen.push(req); return { ok: true, text: 'ok' }; },
  });
  try {
    const r = await C.aiChat({ messages: [{ role: 'user', content: '본문' }], attachment: { path: '/files/a.pdf', name: 'a.pdf' } });
    assert.equal(r.ok, true);
    assert.deepEqual(seen[0].attachment, { path: '/files/a.pdf', name: 'a.pdf' });
    await C.aiChat({ messages: [{ role: 'user', content: '본문' }] });
    assert.equal(seen[1].attachment, undefined, '첨부 없으면 undefined 그대로');
  } finally {
    C.setAiNativeForTest(null);
  }
});

test('Android 첨부: aiChatFile로 attachmentJson을 넘기고, 없으면 aiChat 그대로', async () => {
  const calls = [];
  const g = globalThis;
  const answer = (id, obj) => setTimeout(() => g.window.__dwAi(id, obj), 0);
  g.window = {
    DoorWestAi: {
      aiChat: (id, system, messagesJson, maxTokens) => { calls.push(['aiChat', id, system, messagesJson, maxTokens]); answer(id, { ok: true, text: 'hi' }); return true; },
      aiChatFile: (id, system, messagesJson, maxTokens, attachmentJson) => { calls.push(['aiChatFile', id, system, messagesJson, maxTokens, attachmentJson]); answer(id, { ok: true, text: 'file-ok' }); return true; },
    },
  };
  C.setAiNativeForTest(null);
  try {
    assert.deepEqual(await C.aiChat({ system: 'sys', messages: [{ role: 'user', content: 'hi' }] }), { ok: true, text: 'hi' });
    assert.equal(calls[0][0], 'aiChat');
    assert.deepEqual(calls[0].slice(2), ['sys', JSON.stringify([{ role: 'user', content: 'hi' }]), 1000], '첨부 없으면 인자 그대로(바이트 동일)');
    assert.deepEqual(await C.aiChat({ messages: [{ role: 'user', content: 'hi' }], attachment: { path: '/f/a.pdf', name: 'a.pdf' } }), { ok: true, text: 'file-ok' });
    assert.equal(calls[1][0], 'aiChatFile');
    assert.deepEqual(JSON.parse(calls[1][5]), { path: '/f/a.pdf', name: 'a.pdf' });
  } finally {
    delete g.window;
    C.setAiNativeForTest(null);
  }
});

test('답의 마크다운 기호는 화면에서 걷어 낸다', () => {
  const md = '## 요약\n**기한**: 12월 5일\n- 신청서\n* 사진 1장\n\n\n\n`코드` 끝';
  assert.equal(C.aiPlainText(md), '요약\n기한: 12월 5일\n• 신청서\n• 사진 1장\n\n코드 끝');
  assert.equal(C.aiPlainText('2*3*4 = 24'), '2*3*4 = 24');
});
