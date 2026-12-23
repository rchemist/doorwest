// AI 패널의 터미널 창: CLI의 대화형 화면을 xterm.js로 그린다. 프로세스·상태 판정은
// Rust(src-tauri/src/agent/term.rs)가 한다.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { FitAddon } from '@xterm/addon-fit';
import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';

import { button, el, permissionCard, type RequestCard } from './ai-cards';
import type { ToolSummary } from './ai-client';
import { currentLang, t, tx } from './i18n';
import { isWindows } from './platform';

export type TermState = 'none' | 'starting' | 'running' | 'waiting' | 'idle' | 'exited';

const STATES: Record<TermState, () => string> = {
  none: () => t('시작 전'),
  starting: () => t('연결하는 중'),
  running: () => t('실행 중'),
  waiting: () => t('확인 필요'),
  idle: () => t('대기'),
  exited: () => t('끝남'),
};

/** 한글은 라틴 두 칸 폭이어야 벌어지지 않는다: D2Coding이 있으면 그것, 없으면 Menlo 두 칸에
 * 맞춰 키운 시스템 글꼴(app.css의 `DW Term Hangul`). */
const FONTS = '"D2Coding", "DW Term Hangul", Menlo, monospace';

interface Card {
  id: number;
  requestId: string;
  tool: string;
  summary: ToolSummary;
  sessionScope: boolean;
}

export class TerminalPane {
  readonly element = el('div', 'ai-term');
  private status = el('span', 'ai-term-state');
  private cards = el('div', 'ai-term-cards');
  private screen = el('div', 'ai-term-screen');
  private startBtn: HTMLButtonElement;
  private stopBtn: HTMLButtonElement;
  private xterm: Terminal | null = null;
  private fit = new FitAddon();
  private open: Map<string, RequestCard> = new Map();
  /** 지금 터미널의 번호. 지난 터미널의 늦은 알림을 거른다. */
  private id = 0;
  private state: TermState = 'none';

  constructor(
    private activeDocId: () => string | null,
    private profile: () => string | null,
    /** 답해야 할 카드가 떴다. */
    onAttention: () => void,
  ) {
    const bar = el('div', 'ai-term-bar');
    this.startBtn = button(t('시작'), () => void this.start(), true);
    this.stopBtn = button(t('중지'), () => void invoke('term_stop'));
    this.status.setAttribute('role', 'status');
    bar.append(el('span', '', 'Claude Code'), this.status, this.startBtn, this.stopBtn);
    this.element.append(bar, this.cards, this.screen);
    this.element.hidden = true;
    this.show('none');

    void listen<{ id: number; data: string }>('term-output', ({ payload }) => {
      if (payload.id !== this.id) return;
      this.xterm?.write(Uint8Array.from(atob(payload.data), (c) => c.charCodeAt(0)));
    });
    void listen<{ id: number; state: TermState }>('term-status', ({ payload }) => {
      if (payload.id !== this.id) return;
      this.show(payload.state);
      if (payload.state === 'exited') this.closeCards();
    });
    void listen<Card>('term-permission', ({ payload }) => {
      if (payload.id !== this.id) return;
      const card = permissionCard(payload.requestId, payload.tool, payload.summary, payload.sessionScope);
      this.open.set(payload.requestId, card);
      this.cards.append(card.element);
      onAttention();
    });
    void listen<{ id: number; requestId: string }>('term-permission-closed', ({ payload }) => {
      if (payload.id === this.id) this.open.get(payload.requestId)?.close();
    });
    new ResizeObserver(() => this.resize()).observe(this.screen);
  }

  focus(): void {
    this.xterm?.focus();
  }

  private show(state: TermState): void {
    this.state = state;
    this.status.dataset.state = state;
    this.status.textContent = STATES[state]();
    const live = state !== 'none' && state !== 'exited';
    this.startBtn.hidden = live;
    this.stopBtn.hidden = !live;
  }

  private closeCards(): void {
    for (const card of this.open.values()) card.close();
  }

  private resize(): void {
    if (!this.xterm || this.element.hidden || this.screen.clientWidth === 0) return;
    this.fit.fit();
  }

  private screenReady(): Terminal {
    if (this.xterm) return this.xterm;
    const xterm = new Terminal({
      fontFamily: FONTS,
      fontSize: 12,
      scrollback: 5000,
      // ConPTY가 다시 그리는 방식에 맞춰 줄 바꿈을 다룬다.
      ...(isWindows ? { windowsPty: { backend: 'conpty' as const } } : {}),
    });
    xterm.loadAddon(this.fit);
    xterm.open(this.screen);
    xterm.onData((data) => void invoke('term_write', { data }));
    xterm.onResize(({ cols, rows }) => void invoke('term_resize', { cols, rows }));
    this.xterm = xterm;
    return xterm;
  }

  private async start(): Promise<void> {
    if (this.state === 'starting') return;
    this.id = Date.now();
    this.cards.replaceChildren();
    this.open.clear();
    this.show('starting');
    // xterm은 처음 그린 글자 폭을 기억한다: 글꼴을 읽고 나서 그린다.
    await document.fonts.load('12px "DW Term Hangul"', '한').catch(() => {});
    const xterm = this.screenReady();
    xterm.reset();
    this.fit.fit();
    const id = this.id;
    try {
      await invoke('term_start', {
        id,
        cols: xterm.cols,
        rows: xterm.rows,
        profile: this.profile(),
        docId: this.activeDocId(),
        uiLang: currentLang(),
      });
      // 기다리는 사이 상태 알림이 먼저 왔을 수 있다.
      if (id === this.id && (this.state as TermState) === 'starting') this.show('running');
      xterm.focus();
    } catch (e) {
      if (id !== this.id) return;
      this.show('exited');
      xterm.writeln(
        String(e) === 'not-installed' || String(e) === 'needs-update'
          ? tx('{agent} 설치가 필요합니다', { agent: 'Claude Code' })
          : tx('{agent}에서 요청을 처리하지 못했습니다', { agent: 'Claude Code' }),
      );
    }
  }
}
