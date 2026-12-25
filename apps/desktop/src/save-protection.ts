// 암호가 걸린 문서를 디스크에 쓸 때의 판정. 평문으로 물러서는 길은 사람이 고른 것 하나뿐이다.

/** 엔진이 받는 새 암호의 최소 길이. */
export const MIN_PASSWORD = 5;

export interface SaveIntent {
  /** 사람이 저장을 시켰다. 아니면(에이전트) 묻지 않는다. */
  interactive: boolean;
  /** 다른 이름으로 저장: 암호를 뺄지 고를 수 있다. */
  saveAs?: boolean;
}

export type SavePlan =
  | { kind: 'plain' }
  | { kind: 'encrypt'; password: string }
  /** 새 암호를 묻는다. */
  | { kind: 'ask' }
  /** 가진 암호로 걸지, 뺄지 묻는다. */
  | { kind: 'choose'; password: string }
  | { kind: 'refuse' };

export function savePlan(protectedDoc: boolean, password: string | null, intent: SaveIntent): SavePlan {
  if (!protectedDoc) return { kind: 'plain' };
  const usable = password !== null && password.length >= MIN_PASSWORD ? password : null;
  if (usable === null) return intent.interactive ? { kind: 'ask' } : { kind: 'refuse' };
  return intent.interactive && intent.saveAs ? { kind: 'choose', password: usable } : { kind: 'encrypt', password: usable };
}

/** 사람의 답. 'none'은 '암호 없이 저장'을 고른 것이다. null은 취소. */
export type PasswordAnswer = { password: string } | 'none' | null;

export interface PasswordAsker {
  create(): Promise<PasswordAnswer>;
  choose(password: string): Promise<PasswordAnswer>;
}

/** 저장을 그만뒀다. 알릴 것이 없다. */
export class SaveCancelled extends Error {
  constructor() {
    super('save-cancelled');
  }
}

/** 에이전트 저장을 막는 답. 암호는 싣지 않는다. */
export const AGENT_REFUSED =
  'Not saved: this document is password protected and DoorWest has no password for it. Nothing was written. Ask the user to save it in DoorWest.';

/** 쓸 암호를 정한다. null이면 평문으로 쓴다. */
export async function passwordFor(plan: SavePlan, ask: PasswordAsker | null): Promise<string | null> {
  if (plan.kind === 'plain') return null;
  if (plan.kind === 'encrypt') return plan.password;
  if (plan.kind === 'refuse') throw new Error(AGENT_REFUSED);
  if (!ask) throw new Error('password-unavailable');
  const answer = plan.kind === 'ask' ? await ask.create() : await ask.choose(plan.password);
  if (answer === null) throw new SaveCancelled();
  return answer === 'none' ? null : answer.password;
}
