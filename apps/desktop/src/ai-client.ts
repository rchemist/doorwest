// AI 패널이 Rust 에이전트 층(src-tauri/src/agent)과 주고받는 모양. 명령 호출과 `agent-event`.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { t } from './i18n';

/** 패널에서 고르는 에이전트. 앞의 것이 기본이다. 이름은 제품 이름이라 번역하지 않는다. */
export const AGENTS = [
  { id: 'claude', name: 'Claude Code', command: 'claude', setup: 'https://code.claude.com/docs/en/setup', update: 'claude update' },
  { id: 'codex', name: 'Codex', command: 'codex', setup: 'https://developers.openai.com/codex/cli', update: 'codex update' },
  { id: 'agy', name: 'Antigravity', command: 'agy', setup: 'https://antigravity.google/docs', update: 'agy update' },
  { id: 'glm', name: 'GLM', command: 'claude', setup: 'https://code.claude.com/docs/en/setup', update: 'claude update' },
  { id: 'muse', name: 'Muse', command: 'muse', setup: 'https://dev.meta.ai', update: 'muse update' },
  // 앱이 모델 서버와 직접 이야기한다(src-tauri/src/local). 프로필 자리에 더해 둔 모델의 id가 온다.
  {
    id: 'local',
    get name() {
      return t('로컬 LLM');
    },
    command: '',
    setup: '',
    update: '',
  },
] as const;

export type AgentInfo = (typeof AGENTS)[number];

/** 프로필을 둘 수 있는 에이전트(설정 폴더를 바꿀 수 있는 것). agy·muse는 앱이 만든 폴더만 쓴다. */
export const PROFILE_AGENTS: ReadonlyArray<AgentInfo['id']> = ['claude', 'codex', 'agy', 'muse'];

export interface Profile {
  id: string;
  name: string;
  agent: AgentInfo['id'];
  dir: string;
}

/** 로컬 LLM의 실패(글은 local-settings.ts `localProblem`). */
export type LocalKind =
  | 'local-none'
  | 'local-off'
  | 'local-no-model'
  | 'local-too-long'
  | 'local-no-tools'
  | 'local-denied'
  | 'local-lost'
  | 'local-key'
  | 'local-remote';

export interface AgentStatus {
  state: 'not-installed' | 'needs-update' | 'no-key' | LocalKind | 'ready';
  version: string | null;
  working: boolean;
}

export interface ToolSummary {
  text: string;
  /** doc_write의 블록 수. */
  blocks?: number;
  /** 묻고 하는 문서 동작. `text`는 경로(버리기는 docId). */
  action?: 'open' | 'overwrite' | 'discard';
}

export interface AgentChange {
  docId: string;
  applied: boolean;
  changeSeqBefore: number;
  changeSeqAfter: number;
}

export interface Question {
  question: string;
  header?: string;
  options: Array<{ label: string; description?: string; preview?: string }>;
  multiSelect?: boolean;
  /** 예·아니오 질문(선택지 글은 "true"·"false"). */
  boolean?: boolean;
}

export type ErrorKind =
  | LocalKind
  | 'not-installed'
  | 'needs-update'
  | 'no-key'
  | 'signed-out'
  | 'rate-limit'
  | 'overloaded'
  | 'network'
  | 'unsafe-tools'
  | 'failed'
  | 'crashed';

export type AgentEvent =
  | { type: 'status'; state: 'starting' | 'ready' | 'working' | 'idle' | 'ended'; reason?: string }
  | { type: 'turn_start'; messageId: number }
  | { type: 'dropped'; messageIds: number[] }
  | { type: 'text_delta'; text: string }
  | { type: 'text'; text: string }
  | { type: 'tool_start'; id: string; name: string; summary: ToolSummary }
  | {
      type: 'tool_end';
      id: string;
      name: string;
      summary: ToolSummary;
      ok: boolean;
      denied: boolean;
      change?: AgentChange;
    }
  | { type: 'permission_request'; requestId: string; tool: string; summary: ToolSummary; sessionScope: boolean }
  | { type: 'question'; requestId: string; questions: Question[] }
  | { type: 'request_closed'; requestId: string }
  | { type: 'resume'; ok: boolean }
  | { type: 'result'; ok: boolean; interrupted: boolean }
  | { type: 'rate_limit'; window: 'five_hour' | 'seven_day'; utilization: number; resetsAt: number }
  | { type: 'error'; kind: ErrorKind; message: string };

/** 재개한 대화의 지난 말(journal.rs): 사용자 글·답 글·단계 요약. */
export type JournalEntry =
  | { k: 'user'; text: string }
  | { k: 'text'; text: string }
  | { k: 'tool'; name: string; text: string; ok: boolean; denied: boolean };

export interface SendInput {
  text: string;
  activeDocId: string | null;
  activeDocName: string | null;
  openPaths: string[];
  /** 첨부할 파일의 원래 경로. */
  attachments: string[];
  /** 앱 화면 언어. 첫 메시지로 사용자 언어를 알 수 없을 때 따른다. */
  uiLang: string;
  /** 여러 에이전트 흐름의 역할. 있으면 그 역할의 새 대화다. */
  role?: 'drafter' | 'reviewer';
  /** 흐름에서 사용자가 적은 일(답할 언어를 고른다). */
  task?: string;
}

export interface TrustInfo {
  state: 'no-config' | 'trusted' | 'not-trusted' | 'unreadable';
  folder: string;
}

export interface PickedFile {
  path: string;
  name: string;
  size: number;
  problem: 'not-found' | 'too-large' | null;
}

export const agent = {
  status: (id: AgentInfo['id'], profile: string | null = null) =>
    invoke<AgentStatus>('agent_status', { agent: id, profile }),
  send: (input: SendInput, id: AgentInfo['id'], profile: string | null) =>
    invoke<{ messageId: number; queued: boolean }>('agent_send', { ...input, agent: id, profile }),
  interrupt: () => invoke<void>('agent_interrupt'),
  pickAttachments: () => invoke<PickedFile[]>('agent_attach_pick'),
  inspectAttachments: (paths: string[]) => invoke<PickedFile[]>('agent_attach_inspect', { paths }),
  answer: (requestId: string, allow: boolean, scope?: 'once' | 'session', updatedInput?: unknown) =>
    invoke<boolean>('agent_answer', { requestId, allow, scope, updatedInput }),
  /** `keepChat`: 흐름의 차례만 끝내고 사용자의 대화는 다음에 이어 간다. */
  stop: (keepChat = false) => invoke<void>('agent_stop', { keepChat }),
  openTerminal: (id: AgentInfo['id'], profile: string | null) =>
    invoke<void>('agent_open_terminal', { agent: id, profile }),
  /** 이어 갈 수 있는 지난 대화의 말들. 없으면 빈 목록. */
  journal: (id: AgentInfo['id'], profile: string | null) =>
    invoke<JournalEntry[]>('agent_journal', { agent: id, profile }),
  profiles: () => invoke<Profile[]>('agent_profiles'),
  addProfile: (name: string, id: string, folder: string) =>
    invoke<Profile>('agent_profile_add', { name, agent: id, folder }),
  removeProfile: (id: string) => invoke<void>('agent_profile_remove', { id }),
  trustStatus: () => invoke<TrustInfo>('agent_trust_status'),
  /** 사용자가 버튼을 눌렀을 때만 부른다. */
  trustSet: () => invoke<void>('agent_trust_set'),
  listen: (handler: (event: AgentEvent) => void) =>
    listen<AgentEvent>('agent-event', ({ payload }) => handler(payload)),
};
