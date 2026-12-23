// AI 연결: 웹이 네이티브를 만지는 유일한 모듈. 다른 화면·시트는 이 파일을 통해서만
// 저장·설정·모델 목록·대화를 부른다. 전송 형식은 어댑터 뒤에 둔다.
// 네이티브 보고서(scratchpad/ai-native-report.md "JS-facing 계약")와 같은 말로 맞춘다.
// - Android window.DoorWestAi: aiSave(id, provider, format, baseUrl, model, key) ·
//   aiConfig(id) · aiClear(id) · aiModels(id) · aiChat(id, system, messagesJson, maxTokens) ·
//   aiChatFile(id, system, messagesJson, maxTokens, attachmentJson).
//   id는 웹이 정한 1 이상 정수, 받아들이면 곧바로 true. 결과는 한 번 window.__dwAi(id, <객체>)로 온다.
//   key "" = 기존 키 유지, messagesJson = 문자열로 된 JSON 배열, system "" 허용.
//   attachmentJson = 문자열로 된 JSON {"path", "name"} 한 조각(첨부 있을 때만 aiChatFile로).
// - iOS Tauri 명령 ai_save / ai_config / ai_clear / ai_models / ai_chat: 프라미스가 결과 봉투를
//   그대로 돌려준다(이벤트·거절 아님). 인수는 camelCase(baseUrl, maxTokens, attachment),
//   ai_save의 key 생략 = "". ai_chat의 attachment 생략 = 첨부 없음.
// - 봉투: {"ok":true,...} / {"ok":false,"error":{kind,status?}}. aiConfig의 봉투는 {ok, config|null}.
// 어느 쪽도 없으면(데스크톱·개발 브라우저) config는 null, 나머지는 config 종류 오류.
// 키는 이 모듈에 두지 않는다. 저장할 때 인자로 한 번 넘기고, 읽는 길은 만들지 않는다(aiConfig는 hasKey만).
import { getLocale } from './i18n.ts';
import { t } from './i18n.ts';
import { maskForHandoff, truncateForHandoff } from './ai-handoff.ts';
import type { Locale } from './i18n.ts';

export type AiFormat = 'openai' | 'anthropic';
export type AiProviderId = 'claude' | 'openai' | 'gemini' | 'openrouter' | 'custom';

export type AiPreset = {
  id: AiProviderId;
  /** custom은 기본값. 저장할 때 사용자가 고른 값으로 바뀐다. */
  format: AiFormat;
  baseUrl: string;
  keyRequired: boolean;
  baseEditable: boolean;
  /** Claude·OpenAI·Gemini·OpenRouter는 번역 없이 그대로 둔다. */
  name: string;
};

/** 제공자와 형식. 모델 ID는 박지 않는다(연결 확인 때 목록으로 받는다). */
export const AI_PRESETS: AiPreset[] = [
  { id: 'claude', format: 'anthropic', baseUrl: 'https://api.anthropic.com/v1', keyRequired: true, baseEditable: false, name: 'Claude' },
  { id: 'openai', format: 'openai', baseUrl: 'https://api.openai.com/v1', keyRequired: true, baseEditable: false, name: 'OpenAI' },
  { id: 'gemini', format: 'openai', baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai', keyRequired: true, baseEditable: false, name: 'Gemini' },
  { id: 'openrouter', format: 'openai', baseUrl: 'https://openrouter.ai/api/v1', keyRequired: true, baseEditable: false, name: 'OpenRouter' },
  { id: 'custom', format: 'openai', baseUrl: '', keyRequired: false, baseEditable: true, name: t("직접 입력") },
];

export function aiPresetOf(id: string): AiPreset {
  return AI_PRESETS.find((p) => p.id === id) ?? AI_PRESETS[0];
}

/** 저장 묶음을 보여 줄 이름. 모르는 id는 그대로 둔다. */
export function aiProviderName(id: string): string {
  return aiPresetOf(id).id === id ? aiPresetOf(id).name : id;
}

export type AiConfig = {
  provider: string;
  format: AiFormat;
  baseUrl: string;
  model: string;
  hasKey: boolean;
};

export type AiSaveInput = {
  provider: string;
  format: AiFormat;
  baseUrl: string;
  model: string;
  /** 없으면 기존 키를 둔다. */
  key?: string;
};

export type AiErrorKind = 'auth' | 'rate' | 'network' | 'http' | 'config' | 'file_unsupported' | 'file_too_big';
export type AiError = { kind: AiErrorKind; status?: number };
export type AiChatMessage = { role: 'user' | 'assistant'; content: string };

/** 파일 첨부: 앱 저장소 안의 PDF 파일 경로(네이티브가 직접 읽는다).
 *  base64를 JS 다리로 넘기지 않는다. 첨부는 마지막 사용자 메시지에 붙는다. */
export type AiAttachment = { path: string; name: string };

export const AI_MAX_TOKENS = 1000;

/** 번호를 가린 글에서 보내기·보여주기 한 변수(text)를 만든다. 시트 미리 보기와 aiChat에 같은 값을 쓴다. */
export function buildAiSendText(question: string | null, raw: string, limit?: number): { text: string; count: number } {
  const { masked, count } = maskForHandoff(raw);
  const body = truncateForHandoff(masked, limit);
  return { text: question == null ? body : `${question}\n---\n${body}`, count };
}

/** 종류별 토스트. http·config는 같은 한 줄(자세히는 로그에만, 상태 코드까지). */
export function aiErrorMessage(kind: AiErrorKind): string {
  switch (kind) {
    case 'auth': return t("키를 확인해 주세요");
    case 'rate': return t("잠시 뒤 다시 해 주세요");
    case 'network': return t("연결을 확인해 주세요");
    case 'file_unsupported': return t("이 모델은 파일을 받지 못해요. 글로 보내 보세요");
    case 'file_too_big': return t("파일이 너무 커요. 글로 보내 보세요");
    default: return t("AI 답을 받지 못했어요");
  }
}

/** 모르는 모양의 실패를 종류로. 로그에는 상태 코드까지 남기고 화면에는 종류만. */
export function aiKindOf(e: unknown): AiErrorKind {
  const k = (e as Partial<AiError> | null)?.kind;
  return k === 'auth' || k === 'rate' || k === 'network' || k === 'http' || k === 'config'
    || k === 'file_unsupported' || k === 'file_too_big' ? k : 'http';
}

/** 첨부 호출의 실패를 글로 보내기로 바꿀 수 있는지. 첨부 호출에서만 뜻이 있다. */
export function aiCanFallbackToText(kind: AiErrorKind): boolean {
  return kind === 'file_unsupported' || kind === 'file_too_big' || kind === 'network';
}

// ── 프롬프트(한 곳). 화면 언어로 답하게 시스템 문장에 UI 언어 이름을 적는다. ──

const UI_LANG_NAME: Record<Locale, string> = {
  ko: 'Korean', en: 'English', ja: 'Japanese', 'zh-Hans': 'Simplified Chinese',
  'zh-Hant': 'Traditional Chinese', es: 'Spanish', fr: 'French', de: 'German',
  pt: 'Portuguese', vi: 'Vietnamese',
};

export function aiUiLanguageName(locale: Locale = getLocale()): string {
  return UI_LANG_NAME[locale] ?? 'English';
}

/** 답을 화면용 평문으로. 모델이 마크다운(**굵게**, # 제목, - 목록)을 섞어도 기호가 그대로 보이지 않게 한다. */
export function aiPlainText(answer: string): string {
  return answer
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .map((line) => line
      .replace(/^\s{0,3}#{1,6}\s+/, '')
      .replace(/^(\s*)[-*+]\s+/, '$1• ')
      .replace(/\*\*(.+?)\*\*/g, '$1')
      .replace(/__(.+?)__/g, '$1')
      .replace(/`([^`]+)`/g, '$1'))
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** 요약에 보내는 글의 앞쪽 상한(자). 넘기기(복사·공유, 3만 자)보다 넓다 — 키로 묻는 요약은 긴 문서의
 *  뒷부분까지 담아야 요점이 빠지지 않는다. 모델 문맥(수십만 토큰)에 비해 넉넉히 작다. */
export const AI_SUMMARY_LIMIT = 120000;

/** 원문 길이(자)에 맞춘 요약 분량. 짧은 안내문은 세 줄, 긴 규정·공고는 절마다 요점을 둔다.
 *  maxTokens는 그 분량이 잘리지 않을 만큼(긴 문서일수록 크게). */
export type AiSummaryPlan = { tier: 1 | 2 | 3 | 4; shape: string; maxTokens: number };

export function aiSummaryPlan(chars: number): AiSummaryPlan {
  if (chars <= 2000) {
    return { tier: 1, maxTokens: AI_MAX_TOKENS, shape: 'Write exactly three lines.' };
  }
  if (chars <= 10000) {
    return { tier: 2, maxTokens: 1500,
      shape: 'Start with one sentence on what the document is and who it is for, then 5 to 8 bullet points with the key facts.' };
  }
  if (chars <= 40000) {
    return { tier: 3, maxTokens: 2500,
      shape: 'Start with one or two sentences on what the document is and who it is for, then group 8 to 15 bullet points ' +
        'under short headings that follow the document\'s own sections.' };
  }
  return { tier: 4, maxTokens: 4000,
    shape: 'Start with two or three sentences on what the document is and who it is for, then group 15 to 25 bullet points ' +
      'under short headings that follow the document\'s own sections, covering the whole document from start to end.' };
}

/** 읽기 요약용. 본문(text)은 사용자 메시지로 따로 가고, 지시는 여기만 둔다. 분량은 원문 길이(chars)에 따른다
 *  (짧으면 세 줄, 길면 절별 요점). 기한·준비물은 있을 때만 따로 묶는다. */
export function aiSummarySystem(locale: Locale = getLocale(), chars = 0): string {
  const lang = aiUiLanguageName(locale);
  return `You are a helpful assistant. Answer in ${lang}. ` +
    `Summarize the following document. ${aiSummaryPlan(chars).shape} ` +
    `Keep the concrete facts a reader must act on: dates, amounts, numbers, eligibility, conditions, exceptions, ` +
    `required documents, and who must do what. Do not just describe the document's topic or headings. ` +
    `Then add a "Deadlines" section and an "Items to prepare" section only when the document states any. ` +
    `Write headings in ${lang} too. Use plain text, no Markdown; start bullet points with "- ". ` +
    `Keep masked numbers exactly as written; never restore or guess hidden digits.`;
}

/** 더보기에서 고른 질문과 함께 물을 때. 질문+본문이 사용자 메시지로 가고, 언어 지시는 여기만 둔다. */
export function aiAskSystem(locale: Locale = getLocale()): string {
  return `You are a helpful assistant. Answer in ${aiUiLanguageName(locale)}. ` +
    `Answer the user's question about the document text that follows it. Use plain text, no Markdown. ` +
    `Keep masked numbers exactly as written; never restore or guess hidden digits.`;
}

// ── 전송(어댑터). 네이티브 쪽과 이름을 맞춘다. ──

export type AiChatResult = { ok: true; text: string } | { ok: false; error: AiError };
export type AiModelsResult = { ok: true; models: string[] } | { ok: false; error: AiError };

type AiNative = {
  save(input: AiSaveInput): Promise<void>;
  config(): Promise<AiConfig | null>;
  clear(): Promise<void>;
  models(): Promise<AiModelsResult>;
  /** 저장 없이 시험: 이 호출의 값만 쓰고 저장된 연결은 건드리지 않는다. */
  testModels(input: { format: AiFormat; baseUrl: string; key: string }): Promise<AiModelsResult>;
  chat(req: { system?: string; messages: AiChatMessage[]; maxTokens: number; attachment?: AiAttachment }): Promise<AiChatResult>;
};

/** 시험 전용 가짜 전송. 앱에서는 부르지 않는다. */
let testAdapter: AiNative | null = null;
export function setAiNativeForTest(a: AiNative | null): void {
  testAdapter = a;
}

// Android window.DoorWestAi: id가 첫 인수, 결과는 window.__dwAi(id, <객체>)로 한 번 온다.
// aiChatFile은 첨부 있을 때만 쓰는 별도 다리다. 첨부 없으면 aiChat 그대로(바이트 동일).
type DoorWestAi = {
  aiSave(id: number, provider: string, format: string, baseUrl: string, model: string, key: string): boolean;
  aiConfig(id: number): boolean;
  aiClear(id: number): boolean;
  aiModels(id: number): boolean;
  aiTestModels(id: number, format: string, baseUrl: string, key: string): boolean;
  aiChat(id: number, system: string, messagesJson: string, maxTokens: number): boolean;
  aiChatFile(id: number, system: string, messagesJson: string, maxTokens: number, attachmentJson: string): boolean;
};
const android = (): DoorWestAi | undefined =>
  (window as unknown as { DoorWestAi?: DoorWestAi }).DoorWestAi;

let nextId = 1;
const pending = new Map<number, (v: any) => void>();
function ensureAiCallback(): void {
  const w = window as unknown as { __dwAi?: (id: number, result: any) => void };
  if (!w.__dwAi) {
    w.__dwAi = (id, result) => {
      const r = pending.get(id);
      pending.delete(id);
      r?.(result);
    };
  }
}

/** 네이티브가 돌려준 봉투 {ok, error}를 던지는 쪽(save·clear)으로 바꾼다. */
function throwIfError(v: any): void {
  if (v && v.ok === false) throw { kind: aiKindOf(v?.error), status: v?.error?.status } satisfies AiError;
}

function androidInvoke(method: keyof DoorWestAi, args: unknown[]): Promise<any> {
  return new Promise((resolve, reject) => {
    try {
      ensureAiCallback();
      const b = android();
      if (!b) throw { kind: 'config' } satisfies AiError;
      const id = nextId++;
      if (id <= 0) throw { kind: 'config' } satisfies AiError;
      pending.set(id, resolve);
      const ok = (b[method] as (...a: unknown[]) => boolean).call(b, id, ...args) === true;
      if (!ok) {
        pending.delete(id);
        throw { kind: 'config' } satisfies AiError;
      }
    } catch (e) {
      reject(e);
    }
  });
}

async function invokeNative<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

const androidNative: AiNative = {
  async save(input) {
    // key "" = 기존 키 유지(유일한 "없음" 표기).
    throwIfError(await androidInvoke('aiSave', [input.provider, input.format, input.baseUrl, input.model, input.key ?? '']));
  },
  async config() {
    const v = await androidInvoke('aiConfig', []);
    throwIfError(v);
    if (v?.config == null) return null;
    return v.config as AiConfig;
  },
  async clear() {
    throwIfError(await androidInvoke('aiClear', []));
  },
  async models() {
    return (await androidInvoke('aiModels', [])) as AiModelsResult;
  },
  async testModels(input) {
    return (await androidInvoke('aiTestModels', [input.format, input.baseUrl, input.key])) as AiModelsResult;
  },
  async chat(req) {
    const sys = req.system ?? '';
    const msgs = JSON.stringify(req.messages);
    const max = Math.max(1, Math.floor(req.maxTokens));
    if (req.attachment) {
      // attachmentJson은 문자열로 된 JSON {"path", "name"} 한 조각이다(바이트는 네이티브가 읽는다).
      return (await androidInvoke('aiChatFile', [sys, msgs, max, JSON.stringify(req.attachment)])) as AiChatResult;
    }
    return (await androidInvoke('aiChat', [sys, msgs, max])) as AiChatResult;
  },
};

// iOS Tauri 명령 ai_save / ai_config / ai_clear / ai_models / ai_chat. 결과 봉투를 그대로 돌려준다.
const tauriNative: AiNative = {
  async save(input) {
    // key 생략 = ""와 같음.
    const { key, ...rest } = input;
    throwIfError(await invokeNative('ai_save', key ? { ...rest, key } : { ...rest }));
  },
  async config() {
    const v = await invokeNative<{ ok: boolean; config: AiConfig | null; error?: AiError }>('ai_config', {});
    throwIfError(v);
    return v?.config ?? null;
  },
  async clear() {
    throwIfError(await invokeNative('ai_clear', {}));
  },
  async models() {
    return (await invokeNative<AiModelsResult>('ai_models', {})) ?? { ok: false, error: { kind: 'config' } };
  },
  async testModels(input) {
    return (await invokeNative<AiModelsResult>('ai_models_test', { format: input.format, baseUrl: input.baseUrl, key: input.key })) ?? { ok: false, error: { kind: 'config' } };
  },
  async chat(req) {
    const args: Record<string, unknown> = { messages: req.messages, maxTokens: req.maxTokens };
    if (req.system != null) args.system = req.system;
    if (req.attachment != null) args.attachment = req.attachment;
    return (await invokeNative<AiChatResult>('ai_chat', args)) ?? { ok: false, error: { kind: 'config' } };
  },
};

function pickNative(): AiNative {
  if (testAdapter) return testAdapter;
  if (typeof window !== 'undefined' && android()) return androidNative;
  return tauriNative;
}

function nativeFailed(e: unknown): never {
  // 다리 없음·호출 실패는 전송이 아니라 설정 문제로 본다(화면에는 같은 한 줄).
  if ((e as Partial<AiError> | null)?.kind) throw e;
  throw { kind: 'config' } satisfies AiError;
}

/** 저장 묶음. 키는 절대 안 온다(hasKey만). 없으면 null. */
export async function aiConfig(): Promise<AiConfig | null> {
  try {
    const c = await pickNative().config();
    if (!c) return null;
    const { provider, format, baseUrl, model, hasKey } = c;
    return { provider, format, baseUrl, model, hasKey: hasKey === true };
  } catch {
    return null;
  }
}

/** 연결됨 = 저장 묶음이 있고 모델까지 정해진 상태(모델이 빈 반쪽 저장은 연결 아님). */
export const aiIsConnected = async (): Promise<boolean> => !!(await aiConfig())?.model;

/** 저장. key가 없으면 기존 키를 둔다. 끝난 뒤 호출 쪽이 입력 칸을 비운다. */
export async function aiSave(input: AiSaveInput): Promise<void> {
  try {
    await pickNative().save(input);
  } catch (e) {
    nativeFailed(e);
  }
}

export async function aiClear(): Promise<void> {
  try {
    await pickNative().clear();
  } catch (e) {
    nativeFailed(e);
  }
}

/** 저장 없이 모델 목록을 시험한다(주소·형식·키는 이 호출의 값만). 저장된 연결은 건드리지 않는다. */
export async function aiTestModels(input: { format: AiFormat; baseUrl: string; key: string }): Promise<AiModelsResult> {
  try {
    const r = await pickNative().testModels(input);
    if (r.ok && !Array.isArray(r.models)) return { ok: false, error: { kind: 'http' } };
    return r;
  } catch (e) {
    return { ok: false, error: { kind: aiKindOf(e) } };
  }
}

export async function aiModels(): Promise<AiModelsResult> {
  try {
    const r = await pickNative().models();
    if (r.ok && !Array.isArray(r.models)) return { ok: false, error: { kind: 'http' } };
    return r;
  } catch (e) {
    return { ok: false, error: { kind: aiKindOf(e) } };
  }
}

export async function aiChat(req: { system?: string; messages: AiChatMessage[]; maxTokens?: number; attachment?: AiAttachment }): Promise<AiChatResult> {
  try {
    // 첨부 없으면 키 자체를 뺀다(오늘과 바이트까지 같은 호출).
    const out: { system?: string; messages: AiChatMessage[]; maxTokens: number; attachment?: AiAttachment } =
      { system: req.system, messages: req.messages, maxTokens: req.maxTokens ?? AI_MAX_TOKENS };
    if (req.attachment != null) out.attachment = req.attachment;
    return await pickNative().chat(out);
  } catch (e) {
    return { ok: false, error: { kind: aiKindOf(e) } };
  }
}
