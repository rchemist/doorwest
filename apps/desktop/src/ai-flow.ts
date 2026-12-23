// 두 에이전트 흐름: 작성 → 검토 → 고치기. 앱이 차례를 정하고, 에이전트끼리의 말은
// 우편함(src-tauri/src/mcp/mail.rs)으로 오간다. 화면과 떨어진 부분만 둔다. 지시문은 모델이 읽는
// 영어라 번역하지 않는다.
import type { AgentInfo } from './ai-client';

export interface Letter {
  id: number;
  from: string;
  to: string;
  type: string;
  subject: string;
  body: string;
  outcome?: string;
  replyTo?: number;
  at: number;
  read: boolean;
}

export type Role = 'drafter' | 'reviewer';
export type StepName = 'draft' | 'review' | 'apply';

export interface Step {
  name: StepName;
  role: Role;
  agent: AgentInfo['id'];
  prompt: string;
  /** 이 차례가 끝나면 우편함에 있어야 하는 메시지. */
  expect: { from: Role; to: Role | 'user'; type?: string };
}

/** 사용자가 적은 일은 지시문 안에서 따로 둘러싼다. */
const quoted = (task: string): string => `<task>\n${task}\n</task>`;

export function flowSteps(docId: string, task: string, drafter: AgentInfo['id'], reviewer: AgentInfo['id']): Step[] {
  const doc = `docId "${docId}"`;
  return [
    {
      name: 'draft',
      role: 'drafter',
      agent: drafter,
      expect: { from: 'drafter', to: 'reviewer' },
      prompt: `You are the drafter in a two-agent flow on the open document (${doc}). Another agent will review your work.
The user's task:
${quoted(task)}
1. Write it into that document with the doorwest tools. Do not create or save another file.
2. Then call mail_send {${doc}, to:"reviewer", type:"handoff"} saying what you wrote and what to check.
Do not ask the user questions; use [[...]] for facts you lack. Then end your turn.`,
    },
    {
      name: 'review',
      role: 'reviewer',
      agent: reviewer,
      expect: { from: 'reviewer', to: 'drafter' },
      prompt: `You are the reviewer in a two-agent flow on the open document (${doc}). Do not change the document.
The user's task:
${quoted(task)}
1. Call mail_check {${doc}} to read the drafter's note.
2. Read the document with doc_outline or doc_read.
3. Call mail_send {${doc}, to:"drafter", type:"status"} with at most 5 numbered findings, each with its place and the change you propose.
Then end your turn.`,
    },
    {
      name: 'apply',
      role: 'drafter',
      agent: drafter,
      expect: { from: 'drafter', to: 'user', type: 'worker_done' },
      prompt: `You are the drafter in a two-agent flow on the open document (${doc}). The review has arrived.
The user's task:
${quoted(task)}
1. Call mail_check {${doc}} to read the review.
2. Read the document, then apply the findings you agree with. Do not save unless the task asks.
3. Call mail_send {${doc}, to:"user", type:"worker_done", outcome:"succeeded" or "failed"} saying what you changed and what you did not.
Then end your turn.`,
    },
  ];
}

/** `after`번 뒤에 그 차례의 메시지가 왔는가. */
export function delivered(letters: Letter[], expect: Step['expect'], after: number): boolean {
  return letters.some(
    (l) => l.id > after && l.from === expect.from && l.to === expect.to && (!expect.type || l.type === expect.type),
  );
}

export interface FlowIo {
  /** 한 차례를 돌린다. 턴이 잘 끝나면 true. */
  run(step: Step, index: number): Promise<boolean>;
  thread(): Promise<Letter[]>;
  cancelled(): boolean;
}

export type FlowResult = 'done' | 'stopped' | 'failed' | 'no-message';

export async function runFlow(steps: Step[], io: FlowIo): Promise<FlowResult> {
  for (const [index, step] of steps.entries()) {
    if (io.cancelled()) return 'stopped';
    const before = (await io.thread()).at(-1)?.id ?? 0;
    const ok = await io.run(step, index);
    if (io.cancelled()) return 'stopped';
    if (!ok) return 'failed';
    // 다음 차례가 읽을 것이 없으면 이어 가지 않는다.
    if (!delivered(await io.thread(), step.expect, before)) return 'no-message';
  }
  return 'done';
}
