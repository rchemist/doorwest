// 지금 문서의 우편함: 에이전트끼리·사용자에게 남긴 메시지를 접히는 칸에 보인다(읽기 전용).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { el } from './ai-cards';
import type { Letter } from './ai-flow';
import { t, tx } from './i18n';

/** 우편함은 파일을 따라간다(새 문서를 저장하거나 앱을 다시 켜도 같은 묶음). */
export const bindMail = (docId: string, path: string): Promise<void> => invoke('mail_bind', { docId, path });

export const mailThread = (docId: string): Promise<Letter[]> => invoke<Letter[]>('mail_thread', { docId });

const NAMES: Record<string, () => string> = {
  user: () => t('사용자'),
  assistant: () => t('대화'),
  drafter: () => t('작성'),
  reviewer: () => t('검토'),
  terminal: () => t('터미널'),
};
const TYPES: Record<string, () => string> = {
  status: () => t('상황'),
  question: () => t('질문'),
  handoff: () => t('넘김'),
  worker_done: () => t('작업 끝'),
  escalation: () => t('도움 요청'),
  decision_gate: () => t('결정 요청'),
  task: () => t('진행'),
};
const TASK_STATES: Record<string, () => string> = {
  in_progress: () => t('진행 중'),
  done: () => t('완료'),
  blocked: () => t('막힘'),
};

const name = (id: string): string => NAMES[id]?.() ?? id.replace(/^ext:/, '');

export class MailView {
  readonly element = el('details', 'ai-mail');
  private head = el('summary');
  private list = el('div', 'ai-mail-list');
  private shown = '';

  constructor(private activeDocId: () => string | null) {
    this.element.hidden = true;
    this.element.append(this.head, this.list);
    void listen<{ docId: string }>('mail-changed', ({ payload }) => {
      if (payload.docId !== this.activeDocId()) return;
      // 새 메시지는 펼쳐 보인다.
      this.element.open = true;
      void this.refresh();
    });
  }

  async refresh(): Promise<void> {
    const docId = this.activeDocId();
    const letters = docId ? await mailThread(docId).catch(() => []) : [];
    if (docId !== this.activeDocId()) return;
    this.element.hidden = letters.length === 0;
    this.head.textContent = tx('우편함 {n}개', { n: letters.length });
    this.list.replaceChildren(...letters.map((letter) => this.row(letter)));
    const last = `${docId}:${letters.at(-1)?.id ?? 0}`;
    if (last !== this.shown) this.list.scrollTop = this.list.scrollHeight;
    this.shown = last;
  }

  private row(letter: Letter): HTMLElement {
    const row = el('div', 'ai-mail-item');
    const kind = TYPES[letter.type]?.() ?? letter.type;
    const route = tx('보낸 쪽 {from}, 받는 쪽 {to}', { from: name(letter.from), to: name(letter.to) });
    row.append(el('div', 'ai-detail', `${kind}. ${route}`));
    if (letter.type === 'task') {
      row.append(el('div', 'ai-select', `${TASK_STATES[letter.subject]?.() ?? letter.subject}: ${letter.body}`));
    } else {
      const subject =
        letter.outcome === 'failed' ? tx('끝내지 못함: {subject}', { subject: letter.subject }) : letter.subject;
      row.append(el('strong', 'ai-select', subject), el('div', 'ai-mail-body ai-select', letter.body));
    }
    return row;
  }
}
