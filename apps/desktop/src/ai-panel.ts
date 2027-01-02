// 오른쪽 AI 패널: 연결 상태 안내, 대화(글·작업 단계·카드·변경), 입력, 구독 한도 표시.
// 에이전트 프로세스는 Rust(src-tauri/src/agent)가 띄우고 여기는 `agent-event`를 그리기만 한다.
import { Attachments, fileChip } from './ai-attach';
import { button, el, iconLine, permissionCard, questionCard, stepDetail, toolLabel, type RequestCard } from './ai-cards';
import { ChangeLog, type TurnChanges } from './ai-changes';
import {
  AGENTS,
  agent,
  type AgentEvent,
  type AgentInfo,
  type ErrorKind,
  type PickedFile,
  type Profile,
  type ToolSummary,
} from './ai-client';
import { flowSteps, runFlow, type FlowResult, type Step, type StepName } from './ai-flow';
import { ComposerFocus } from './ai-focus';
import { nextFollow } from './ai-follow';
import { mailThread, MailView } from './ai-mail';
import { openProfiles } from './ai-profiles';
import { renderMarkdown } from './ai-markdown';
import { TerminalPane } from './ai-terminal';
import { glmKeys, openGlmSettings } from './glm-settings';
import { localModels, localProblem, openLocalSettings, whereText, type LocalModel } from './local-settings';
import { currentLang, t, tx } from './i18n';
import { svg } from './icons';
import type { LateWrite } from './mcp-bridge';
import type { Tab, TabBar } from './tabs';
import { isWindows } from './platform';

/** 요청 하나(사용자 말풍선부터 결과까지). */
interface Turn {
  id: number | null;
  element: HTMLElement;
  queued: HTMLElement;
  body: HTMLElement;
  steps: HTMLDetailsElement;
  stepCount: number;
  changes: TurnChanges;
  /** 흘러 들어오는 답 칸과 지금까지의 글. */
  answer: { element: HTMLElement; text: string } | null;
}

const AGENT_KEY = 'dw.ai.agent';

const STEP_LABELS: Record<StepName, () => string> = {
  draft: () => t('작성'),
  review: () => t('검토'),
  apply: () => t('고치기'),
};
const FLOW_ENDS: Record<FlowResult, () => string> = {
  done: () => t('두 에이전트 작업을 마쳤습니다'),
  stopped: () => t('중지했습니다'),
  failed: () => t('작업이 끝나지 않아 멈췄습니다'),
  'no-message': () => t('다음 차례에 넘길 메시지가 없어 멈췄습니다'),
};

/** 도는 흐름. `end`는 지금 차례를 끝낸다. */
interface Flow {
  cancelled: boolean;
  /** 이 차례의 턴이 시작됐다(앞 세션의 늦은 알림과 가른다). */
  armed: boolean;
  agent: AgentInfo;
  end: ((ok: boolean) => void) | null;
}

/** 고른 칸의 값: `에이전트` 또는 `에이전트:프로필`. */
function storedChoice(): { agent: AgentInfo; profile: string | null } {
  const [id, profile] = (localStorage.getItem(AGENT_KEY) ?? '').split(':');
  const found = AGENTS.find((each) => each.id === id);
  return { agent: found ?? AGENTS[0], profile: (found && profile) || null };
}

function errorText(kind: ErrorKind, { name }: AgentInfo): string {
  switch (kind) {
    case 'not-installed':
      return tx('{agent} 설치가 필요합니다', { agent: name });
    case 'needs-update':
      return tx('{agent} 업데이트가 필요합니다', { agent: name });
    case 'no-key':
      return t('GLM 키가 없습니다');
    case 'signed-out':
      return tx('{agent}에 로그인되어 있지 않습니다', { agent: name });
    case 'rate-limit':
      return t('사용 한도에 닿았습니다. 잠시 뒤에 다시 해 주세요');
    case 'overloaded':
      return t('서버가 붐빕니다. 잠시 뒤에 다시 해 주세요');
    case 'network':
      return t('네트워크에 연결하지 못했습니다');
    case 'unsafe-tools':
      return t('예상하지 않은 도구가 켜져 있어 세션을 끝냈습니다');
    case 'failed':
      return tx('{agent}에서 요청을 처리하지 못했습니다', { agent: name });
    case 'crashed':
      return tx('{agent} 실행이 예상하지 않게 끝났습니다', { agent: name });
    default:
      return localProblem(kind) ?? tx('{agent}에서 요청을 처리하지 못했습니다', { agent: name });
  }
}

/** 흐름에 세울 수 있는 에이전트. 로컬 LLM은 모델을 하나 골라야 해서 뺀다. */
const FLOW_AGENTS = AGENTS.filter((each) => each.id !== 'local');

/** 도구 인자에서 변경 항목의 한 줄 요약(Rust protocol::summary와 같은 모양). */
function writeSummary(args: Record<string, unknown>): ToolSummary {
  return Array.isArray(args.blocks)
    ? { text: String(args.position ?? ''), blocks: args.blocks.length }
    : { text: String(args.op ?? '') };
}

const WINDOW_LABELS = { five_hour: () => t('5시간 한도'), seven_day: () => t('7일 한도') };
/** z.ai 모니터 API의 창 이름. */
const GLM_WINDOWS: Record<string, () => string> = {
  '5h': () => t('5시간 한도'),
  '1w': () => t('주간 한도'),
  '1mo': () => t('월간 한도'),
};
const GLM_POLL_MS = 30_000;
const QUIET_SECONDS = 10;

export class AiPanel {
  /** 상태 막대에 끼우는 구독 한도 표시. 알림이 온 적 없으면 비어 있다. */
  readonly usage = el('span', 'ai-usage');
  private usageRows = new Map<string, HTMLElement>();
  private notice = el('div', 'ai-notice');
  /** 로컬 LLM을 쓰는 동안: 문서가 가는 곳. */
  private where = el('div', 'ai-detail ai-where');
  private locals: LocalModel[] = [];
  private log = el('div', 'ai-log');
  /** 새 글을 따라 바닥으로 내려갈지(ai-follow). */
  private follow = true;
  private lastTop = 0;
  private busyLine = iconLine('spinner', '', 'ai-busy');
  private input = el('textarea', 'ai-input');
  private sendBtn: HTMLButtonElement;
  private stopBtn: HTMLButtonElement;
  private changes: ChangeLog;
  private attachments: Attachments;
  private focus: ComposerFocus;
  private turns: Turn[] = [];
  private chosen = storedChoice().agent;
  private profile = storedChoice().profile;
  private select = el('select', 'ai-agent');
  private current: Turn | null = null;
  private cards = new Map<string, RequestCard>();
  private stepRows = new Map<string, HTMLElement>();
  /** 지난 대화를 이미 다시 그렸다. */
  private restored = false;
  private working = false;
  private lastEvent = 0;
  private starting = false;
  private progressLabel: string | null = null;
  private glmOption: HTMLOptionElement | null = null;
  private flow: Flow | null = null;
  private mail: MailView;
  private terminal: TerminalPane;
  private terminalBtn: HTMLButtonElement;
  private flowForm = el('div', 'ai-flow');
  private flowTask = el('textarea', 'ai-input');
  private flowDrafter = el('select', 'ai-agent');
  private flowReviewer = el('select', 'ai-agent');
  private sending: Promise<unknown> = Promise.resolve();
  /** 대화를 새로 시작하면 올라간다. 지난 대화의 늦은 응답을 버린다. */
  private epoch = 0;
  /** 패널이 열리고 닫힐 때(제목 표시줄 단추 상태). */
  onToggled: ((open: boolean) => void) | null = null;

  constructor(
    private element: HTMLElement,
    private tabs: TabBar,
    openInTab: (path: string) => void,
  ) {
    this.focus = new ComposerFocus(element, this.input);
    this.changes = new ChangeLog(tabs, (label) => this.setProgress(label), () => this.focus.take());
    this.attachments = new Attachments(openInTab);
    const activeDoc = (): string | null => this.tabs.active()?.docId ?? null;
    this.mail = new MailView(activeDoc);
    this.terminal = new TerminalPane(activeDoc, () => (this.chosen.id === 'claude' ? this.profile : null), () => {
      if (this.element.hidden) this.toggle();
      this.showTerminal(true);
    });
    // 패널의 단추(보내기·카드 답·되돌리기)를 누른 뒤에는 입력 칸으로 돌아온다.
    element.addEventListener('click', (e) => {
      // 카드에 답했으면 이어지는 답을 따라간다.
      if ((e.target as Element).closest('.ai-question button, .ai-permission button')) this.followBottom();
      // 설정·프로필 창을 연 단추는 뺀다: 포커스는 그 창에 둔다.
      if (!this.terminal.element.hidden) return;
      if ((e.target as Element).closest('button') && !document.querySelector('.dialog-backdrop')) this.focus.take();
    });

    const head = el('div', 'ai-head');
    const title = el('div', 'ai-title');
    title.innerHTML = svg('ai');
    title.append(el('span', '', t('AI 패널')));
    head.append(
      title,
      this.picker(),
      button(t('프로필'), () => void openProfiles(() => void this.fillPicker())),
      button(t('새 대화'), () => void this.reset()),
    );

    this.notice.hidden = true;
    this.where.hidden = true;
    this.busyLine.hidden = true;
    this.log.setAttribute('aria-live', 'polite');
    this.log.addEventListener('scroll', () => {
      this.follow = nextFollow(this.follow, this.lastTop, this.log);
      this.lastTop = this.log.scrollTop;
    });
    // 글이 늘거나(이벤트·카드 결과) 기록 칸이 줄면(작업 중 줄·첨부) 따라 내려간다.
    new MutationObserver(() => this.keepBottom()).observe(this.log, {
      childList: true,
      characterData: true,
      subtree: true,
    });
    new ResizeObserver(() => this.keepBottom()).observe(this.log);

    const composer = el('div', 'ai-composer');
    this.input.rows = 3;
    this.input.placeholder = t('문서에 시킬 일을 적어 주세요');
    this.input.setAttribute('aria-label', t('문서에 시킬 일을 적어 주세요'));
    this.input.addEventListener('keydown', (e) => {
      // 한글 조합 중의 Enter는 글자를 확정하는 키다.
      if (e.key !== 'Enter' || e.shiftKey || e.isComposing || e.keyCode === 229) return;
      e.preventDefault();
      this.submit();
    });
    this.sendBtn = button(t('보내기'), () => this.submit(), true);
    this.stopBtn = button(t('중지'), () => (this.flow ? this.cancelFlow() : void agent.interrupt()));
    this.stopBtn.hidden = true;
    const row = el('div', 'ai-buttons');
    row.append(this.attachments.pickButton, this.stopBtn, this.sendBtn);
    composer.append(this.attachments.element, this.input, row);

    const modes = el('div', 'ai-modes');
    this.terminalBtn = button(t('터미널'), () => this.showTerminal(this.terminal.element.hidden));
    this.terminalBtn.setAttribute('aria-pressed', 'false');
    const flowBtn = button(t('두 에이전트 작업'), () => {
      this.showTerminal(false);
      this.flowForm.hidden = !this.flowForm.hidden;
      if (!this.flowForm.hidden) this.flowTask.focus();
    });
    modes.append(flowBtn, this.terminalBtn);
    this.buildFlowForm();

    element.replaceChildren(
      head,
      this.where,
      modes,
      this.flowForm,
      this.mail.element,
      this.notice,
      this.log,
      this.terminal.element,
      this.busyLine,
      composer,
    );
    void agent.listen((event) => this.on(event));
    window.setInterval(() => void this.showGlmUsage(), GLM_POLL_MS);
    window.setInterval(() => {
      if (this.chosen.id === 'local' && this.working) this.showBusy();
    }, 1000);
    void this.restore();
  }

  toggle(): void {
    this.element.hidden = !this.element.hidden;
    this.onToggled?.(!this.element.hidden);
    if (!this.element.hidden) {
      void this.check();
      void this.restore();
      void this.mail.refresh();
      this.focus.take();
    }
  }

  /** 홈의 "AI에게 맡길 일": 패널을 열고 그 글(과 첨부)로 첫 말을 보낸다. 열린 문서가 없으면 문서 없는 대화다. */
  ask(text: string, files: PickedFile[]): void {
    if (this.element.hidden) this.toggle();
    this.attachments.add(files);
    this.input.value = text;
    this.submit();
  }

  /** 패널을 열고 글을 적어만 둔다. 사람이 이어 적고 보낸다. */
  prefill(text: string): void {
    if (this.element.hidden) this.toggle();
    this.input.value = text;
    this.input.focus();
  }

  /** 고른 에이전트 이름·아이디(홈의 입력 줄에 보인다). */
  get choiceName(): string {
    return this.select.selectedOptions[0]?.textContent || this.chosen.name;
  }

  get choiceId(): AgentInfo['id'] {
    return this.chosen.id;
  }

  get choiceProfile(): string | null {
    return this.profile;
  }

  /** 이어 갈 수 있는 지난 대화를 보이게 연다. 그 대화의 에이전트·프로필이 지금 고른 것과 다르면 맞춘다. */
  openResumed(agentId: string, profile: string | null): void {
    if (this.chosen.id !== agentId || this.profile !== profile) {
      const value = profile ? `${agentId}:${profile}` : agentId;
      this.select.value = value;
      if (this.select.value === value) this.choose(value);
    }
    if (this.element.hidden) this.toggle();
    else void this.restore();
  }

  /** 보고 있는 문서가 바뀌었다. */
  tabChanged(): void {
    void this.mail.refresh();
  }

  private showTerminal(on: boolean): void {
    this.terminal.element.hidden = !on;
    this.element.classList.toggle('term-mode', on);
    this.terminalBtn.setAttribute('aria-pressed', String(on));
    if (on) {
      this.flowForm.hidden = true;
      this.focus.release();
      this.terminal.focus();
    } else {
      this.focus.take();
    }
  }

  // ── 두 에이전트 흐름 ────────────────────────────
  private buildFlowForm(): void {
    this.flowForm.hidden = true;
    const pick = (select: HTMLSelectElement, label: string, chosen: AgentInfo['id']): HTMLLabelElement => {
      for (const each of FLOW_AGENTS) {
        const option = el('option', '', each.name);
        option.value = each.id;
        select.append(option);
      }
      select.value = chosen;
      const wrap = el('label', 'ai-flow-pick');
      wrap.append(el('span', 'ai-detail', label), select);
      return wrap;
    };
    this.flowTask.rows = 3;
    this.flowTask.placeholder = t('지금 문서에 할 일을 적어 주세요');
    this.flowTask.setAttribute('aria-label', this.flowTask.placeholder);
    const row = el('div', 'ai-buttons');
    row.append(button(t('시작'), () => void this.startFlow(), true));
    this.flowForm.append(
      pick(this.flowDrafter, t('작성 에이전트'), 'claude'),
      pick(this.flowReviewer, t('검토 에이전트'), 'codex'),
      this.flowTask,
      row,
    );
  }

  private cancelFlow(): void {
    const flow = this.flow;
    if (!flow) return;
    flow.cancelled = true;
    void agent.interrupt().catch(() => {});
    flow.end?.(false);
  }

  private note(text: string): void {
    this.log.append(el('div', 'ai-detail ai-flow-note', text));
    this.followBottom();
  }

  private async startFlow(): Promise<void> {
    const task = this.flowTask.value.trim();
    const tab = this.tabs.active();
    if (this.flow) return;
    if (this.working || this.starting) {
      this.note(t('지금 하는 일이 끝난 뒤에 시작해 주세요'));
      return;
    }
    if (!tab || !task) {
      this.note(!tab ? t('먼저 문서를 열어 주세요') : t('지금 문서에 할 일을 적어 주세요'));
      return;
    }
    const chosen = (select: HTMLSelectElement): AgentInfo =>
      AGENTS.find((each) => each.id === select.value) ?? AGENTS[0];
    const steps = flowSteps(tab.docId, task, chosen(this.flowDrafter).id, chosen(this.flowReviewer).id);
    const flow: Flow = { cancelled: false, armed: false, agent: chosen(this.flowDrafter), end: null };
    this.flow = flow;
    this.flowForm.hidden = true;
    this.sendBtn.disabled = true;
    this.stopBtn.hidden = false;
    this.setProgress(t('연결하는 중'));
    let result: FlowResult = 'failed';
    try {
      await this.sending;
      // 흐름의 차례는 저마다 새 대화다. 사용자의 대화는 남겨 두고 다음 말에서 이어 간다.
      await agent.stop(true).catch(() => {});
      result = await runFlow(steps, {
        run: (step, index) => this.runStep(flow, step, index, task, tab.docId, tab.record.name),
        thread: () => mailThread(tab.docId),
        cancelled: () => flow.cancelled,
      });
    } catch {
      result = 'failed';
    } finally {
      await agent.stop(true).catch(() => {});
      this.flow = null;
      this.sendBtn.disabled = false;
      this.working = this.starting = false;
      this.setProgress(null);
      this.note(FLOW_ENDS[result]());
    }
  }

  private async runStep(
    flow: Flow,
    step: Step,
    index: number,
    task: string,
    docId: string,
    docName: string,
  ): Promise<boolean> {
    const info = AGENTS.find((each) => each.id === step.agent) ?? AGENTS[0];
    flow.agent = info;
    flow.armed = false;
    const label = tx('{n}/3 {step} 단계 ({agent})', { n: index + 1, step: STEP_LABELS[step.name](), agent: info.name });
    this.setProgress(label);
    const turn = this.addTurn(index === 0 ? `${label}\n${task}` : label, []);
    const ended = new Promise<boolean>((resolve) => (flow.end = resolve));
    try {
      const sent = await agent.send(
        {
          text: step.prompt,
          activeDocId: docId,
          activeDocName: docName,
          openPaths: this.tabs
            .list()
            .map((tab) => tab.record.path)
            .filter(Boolean),
          attachments: [],
          uiLang: currentLang(),
          role: step.role,
          task,
        },
        step.agent,
        null,
      );
      turn.id ??= sent.messageId;
      if (flow.cancelled) return false;
      return await ended;
    } catch (e) {
      const reason = String(e) as ErrorKind;
      const known = reason === 'not-installed' || reason === 'needs-update' || reason === 'no-key';
      turn.body.append(el('div', 'ai-detail', errorText(known ? reason : 'crashed', info)));
      return false;
    } finally {
      flow.end = null;
    }
  }

  /** 흐름의 차례가 끝났는지 본다. */
  private watchFlow(event: AgentEvent): void {
    const flow = this.flow;
    if (!flow) return;
    if (event.type === 'turn_start') flow.armed = true;
    else if (event.type === 'result' && flow.armed) flow.end?.(event.ok && !event.interrupted);
    else if (event.type === 'error') flow.end?.(false);
    // `stopped`는 다음 차례를 띄우며 앞 세션을 끝낸 것이다.
    else if (event.type === 'status' && event.state === 'ended' && event.reason !== 'stopped') flow.end?.(false);
  }

  /** 문서 쪽 일(메뉴 명령)을 시작한다. 입력 칸이 포커스를 붙들지 않는다. */
  releaseFocus(): void {
    this.focus.release();
  }

  /** 끌어 놓은 자리가 패널 위면 첨부로 받는다(좌표는 창 기준 CSS px). */
  acceptDrop(paths: string[], x: number, y: number): boolean {
    if (this.element.hidden || !this.element.contains(document.elementFromPoint(x, y))) return false;
    void this.attachments.drop(paths).then(() => this.focus.take());
    return true;
  }

  /** 에이전트가 문서에 쓰기 직전(mcp-bridge). 이 패널의 요청이 도는 중이면 사본을 뜬다. */
  /** 지금 도는 요청. 문서를 바꾸는 호출이 도착할 때 잡아 둔다. */
  currentRequest(): unknown {
    return this.working ? this.current : null;
  }

  async beforeWrite(tab: Tab, request: unknown): Promise<LateWrite | undefined> {
    const turn = request as Turn | null | undefined;
    if (!turn) return undefined;
    await this.changes.snapshot(turn.changes, tab);
    // 에이전트가 시간 초과로 결과를 못 받은 쓰기도 변경 카드에 남긴다.
    return (tool, args, change) => turn.changes.add(tool, writeSummary(args), change, true);
  }

  // ── 연결 상태 ───────────────────────────────────
  private async check(): Promise<void> {
    void this.showGlmUsage();
    const timer = setTimeout(() => this.setProgress(t('연결 확인 중')), 300);
    try {
      const { chosen, profile } = this;
      const status = await agent.status(chosen.id, profile);
      // 확인하는 사이에 다른 에이전트를 골랐다.
      if (chosen !== this.chosen || profile !== this.profile) return;
      if (status.state === 'ready') this.notice.hidden = true;
      else this.showNotice(status.state, status.version);
    } catch {
      this.showNotice('crashed', null);
    } finally {
      clearTimeout(timer);
      this.setProgress(null);
    }
  }

  private showNotice(kind: ErrorKind, version: string | null): void {
    const card = el('div', 'ai-card');
    card.append(iconLine('agent-warning', errorText(kind, this.chosen), 'ai-card-title'));
    const row = el('div', 'ai-buttons');
    if (kind === 'no-key') {
      row.append(button(t('GLM 설정 열기'), () => this.openGlmSettings(), true));
    }
    if (this.chosen.id === 'local') {
      row.append(button(t('로컬 LLM 설정 열기'), () => this.openLocalSettings(), true));
    }
    if (kind === 'not-installed') {
      card.append(
        el(
          'div',
          'ai-detail',
          isWindows
            ? t('터미널에서 설치한 뒤 다시 확인해 주세요. 안내 주소:')
            : t('Terminal에서 설치한 뒤 다시 확인해 주세요. 안내 주소:'),
        ),
        el('div', 'ai-detail ai-select', this.chosen.setup),
      );
    } else if (kind === 'needs-update') {
      card.append(el('div', 'ai-detail ai-select', this.chosen.update));
      if (version) card.append(el('div', 'ai-detail', tx('지금 버전: {v}', { v: version })));
    }
    row.append(button(t('다시 확인'), () => void this.check()));
    card.append(row);
    this.notice.replaceChildren(card);
    this.notice.hidden = false;
  }

  // ── 보내기 ─────────────────────────────────────
  private submit(): void {
    if (this.flow) return;
    const typed = this.input.value.trim();
    const files = this.attachments.take();
    const text = typed || (files.length ? t('첨부한 파일을 확인해 주세요') : '');
    if (!text) return;
    this.input.value = '';
    this.focus.take();
    const turn = this.addTurn(text, files);
    const epoch = this.epoch;
    const active = this.tabs.active();
    const chosen = this.chosen;
    const profile = this.profile;
    this.starting ||= !this.working;
    this.showBusy();
    // 순서대로 보낸다(첫 보내기는 세션을 띄우느라 잠시 걸린다).
    this.sending = this.sending.then(async () => {
      if (epoch !== this.epoch) return;
      try {
        const sent = await agent.send({
          text,
          activeDocId: active?.docId ?? null,
          activeDocName: active?.record.name ?? null,
          openPaths: this.tabs
            .list()
            .map((tab) => tab.record.path)
            .filter(Boolean),
          attachments: files.map((file) => file.path),
          uiLang: currentLang(),
        }, chosen.id, profile);
        turn.id ??= sent.messageId;
        turn.queued.hidden = !sent.queued || this.current === turn;
      } catch (e) {
        if (epoch !== this.epoch) return;
        this.starting = false;
        this.showBusy();
        this.failSend(turn, typed, files, String(e));
      }
    });
  }

  private failSend(turn: Turn, text: string, files: PickedFile[], reason: string): void {
    this.turns = this.turns.filter((other) => other !== turn);
    turn.element.remove();
    // 입력은 남겨 둔다.
    if (!this.input.value) this.input.value = text;
    this.attachments.add(files);
    if (reason.startsWith('attach-')) {
      this.attachments.warn(t('첨부 파일을 복사하지 못해 보내지 않았습니다'));
      return;
    }
    const kind = reason as ErrorKind;
    const known = ['not-installed', 'needs-update', 'no-key'].includes(kind) || localProblem(kind) !== null;
    if (known) this.showNotice(kind, null);
    else this.showNotice('crashed', null);
  }

  private addTurn(text: string, files: PickedFile[]): Turn {
    const element = el('section', 'ai-turn');
    const queued = el('div', 'ai-detail ai-queued', t('앞의 일이 끝나면 보냅니다'));
    queued.hidden = true;
    const steps = el('details', 'ai-steps');
    steps.hidden = true;
    steps.append(el('summary'));
    const body = el('div', 'ai-body');
    const changes = this.changes.turn();
    const bubble = el('div', 'ai-user', text);
    if (files.length) {
      const chips = el('div', 'ai-chips');
      chips.append(...files.map(fileChip));
      bubble.append(chips);
    }
    element.append(bubble, queued, steps, body, changes.element);
    this.log.append(element);
    this.followBottom();
    const turn: Turn = { id: null, element, queued, body, steps, stepCount: 0, changes, answer: null };
    this.turns.push(turn);
    return turn;
  }

  /** 이어 갈 수 있는 지난 대화가 있으면 그 말들을 다시 그린다(앱을 다시 켰을 때). */
  private async restore(): Promise<void> {
    if (this.restored) return;
    const epoch = this.epoch;
    const { id } = this.chosen;
    const entries = await agent.journal(id, this.profile).catch(() => []);
    // 그 사이 말을 보냈거나 대화를 바꿨으면 그리지 않는다.
    if (!entries.length || epoch !== this.epoch || this.turns.length || this.restored) return;
    this.restored = true;
    let turn: Turn | null = null;
    for (const entry of entries) {
      if (entry.k === 'user') {
        turn = this.addTurn(entry.text, []);
        turn.queued.hidden = true;
      } else if (turn && entry.k === 'text') {
        const answer = el('div', 'ai-answer');
        answer.append(renderMarkdown(entry.text));
        turn.body.append(answer);
      } else if (turn && entry.k === 'tool') {
        const summary: ToolSummary = { text: entry.text };
        this.addStep(turn, `journal-${this.stepRows.size}`, entry.name, summary);
        const row = turn.steps.lastElementChild as HTMLElement;
        this.setStep(row, entry.denied ? 'denied' : entry.ok ? 'done' : 'failed');
        turn.steps.open = false;
      }
    }
    this.log.append(el('div', 'ai-detail ai-resumed', t('지난 대화입니다. 이어서 말하면 이어 갑니다')));
    this.turns = [];
    this.current = null;
  }

  private async reset(): Promise<void> {
    this.cancelFlow();
    this.epoch += 1;
    // 보내는 중(세션을 띄우는 중)이면 끝난 뒤에 끝내야 새 세션이 남지 않는다.
    await this.sending;
    await agent.stop().catch(() => {});
    this.restored = false;
    this.turns = [];
    this.current = null;
    this.cards.clear();
    this.stepRows.clear();
    this.changes.clear();
    this.log.replaceChildren();
    this.follow = true;
    this.working = this.starting = false;
    this.showBusy();
    void this.check();
    void this.restore();
  }

  /** 에이전트(와 프로필) 고르기. 바꾸면 새 대화다. */
  private picker(): HTMLSelectElement {
    const select = this.select;
    select.setAttribute('aria-label', t('에이전트'));
    select.addEventListener('change', () => this.choose(select.value));
    void this.fillPicker();
    return select;
  }

  private async fillPicker(): Promise<void> {
    const profiles: Profile[] = await agent.profiles().catch(() => []);
    this.locals = await localModels().catch(() => []);
    this.glmOption = null;
    this.select.replaceChildren();
    for (const each of AGENTS) {
      if (each.id === 'local') {
        for (const model of this.locals) {
          const own = el('option', '', model.name);
          own.value = `local:${model.id}`;
          this.select.append(own);
        }
      }
      const option = el('option', '', each.id === 'local' ? t('로컬 LLM 추가…') : each.name);
      option.value = each.id;
      this.select.append(option);
      if (each.id === 'glm') this.glmOption = option;
      for (const profile of profiles.filter((p) => p.agent === each.id)) {
        const own = el('option', '', `${each.name} / ${profile.name}`);
        own.value = `${each.id}:${profile.id}`;
        this.select.append(own);
      }
    }
    const value = this.profile ? `${this.chosen.id}:${this.profile}` : this.chosen.id;
    this.select.value = value;
    // 고른 프로필을 지웠으면 그 에이전트의 기본 계정으로 돌아간다.
    if (this.select.value !== value) {
      // 지운 로컬 모델은 돌아갈 기본 계정이 없다.
      const next = this.chosen.id === 'local' ? AGENTS[0].id : this.chosen.id;
      this.select.value = next;
      this.choose(next);
    }
    this.showWhere();
    void this.showGlmUsage();
  }

  private choose(value: string): void {
    const [id, profile] = value.split(':');
    this.chosen = AGENTS.find((each) => each.id === id) ?? AGENTS[0];
    this.profile = profile || null;
    localStorage.setItem(AGENT_KEY, value);
    this.notice.hidden = true;
    // 한도 표시는 에이전트마다 다르다.
    this.usageRows.clear();
    this.usage.replaceChildren();
    if (this.chosen.id === 'glm') {
      void glmKeys().then((keys) => {
        if (!keys.length) this.openGlmSettings();
      });
    }
    this.showWhere();
    if (this.chosen.id === 'local' && !this.profile) this.openLocalSettings();
    void this.reset();
  }

  private showWhere(): void {
    const model = this.chosen.id === 'local' ? this.locals.find((each) => each.id === this.profile) : undefined;
    this.where.hidden = !model;
    this.where.textContent = model ? whereText(model) : '';
  }

  /** 더한 모델이 있으면 바로 고른다. */
  private openLocalSettings(): void {
    void openLocalSettings((added) => void this.localChanged(added));
  }

  async localChanged(added: string | null): Promise<void> {
    await this.fillPicker();
    if (added) {
      this.select.value = `local:${added}`;
      this.choose(this.select.value);
    } else {
      void this.check();
    }
  }

  private openGlmSettings(): void {
    void openGlmSettings(() => void this.check());
  }

  /** 고르는 칸의 GLM 항목에 키가 없음을 적고, GLM을 쓰는 중이면 키마다의 한도를 그린다. */
  private async showGlmUsage(): Promise<void> {
    if (this.element.hidden) return;
    const keys = await glmKeys().catch(() => null);
    if (!keys) return;
    if (this.glmOption) this.glmOption.textContent = keys.length ? 'GLM' : t('GLM (키 없음)');
    if (this.chosen.id !== 'glm') return;
    for (const key of keys) {
      for (const limit of key.limits) {
        const label = limit.kind === 'mcp' ? undefined : GLM_WINDOWS[limit.window];
        if (!label || limit.percentage === null) continue;
        this.showBar(`${key.alias}:${limit.window}`, `${key.alias} ${label()}`, limit.percentage, limit.reset_at);
      }
    }
  }

  // ── 화면 상태 ──────────────────────────────────
  private setProgress(label: string | null): void {
    this.progressLabel = label;
    this.showBusy();
  }

  private showBusy(): void {
    const quiet = Math.floor((Date.now() - this.lastEvent) / 1000);
    // 로컬 LLM은 긴 글을 읽거나 서버가 붐비면 몇 분씩 말이 없다.
    const waiting = this.chosen.id === 'local' && this.working && quiet >= QUIET_SECONDS;
    const label =
      this.progressLabel ??
      (waiting
        ? tx('모델의 답을 기다리는 중 ({n}초). 문서가 길거나 서버가 붐비면 오래 걸립니다', { n: quiet })
        : this.working
          ? t('작업 중')
          : this.starting
            ? t('연결하는 중')
            : null);
    this.busyLine.hidden = label === null;
    (this.busyLine.lastElementChild as HTMLElement).textContent = label ?? '';
    this.stopBtn.hidden = !this.working && !this.flow;
  }

  private keepBottom(): void {
    if (this.follow) this.log.scrollTop = this.log.scrollHeight;
  }

  private followBottom(): void {
    this.follow = true;
    this.keepBottom();
  }

  /** 지금 턴. turn_start를 놓쳤으면(패널이 늦게 붙음) 마지막 것. */
  private turn(): Turn | null {
    return this.current ?? this.turns[this.turns.length - 1] ?? null;
  }

  // ── 이벤트 ─────────────────────────────────────
  private on(event: AgentEvent): void {
    this.lastEvent = Date.now();
    this.watchFlow(event);
    switch (event.type) {
      case 'status':
        if (event.state === 'starting') this.starting = true;
        else if (event.state === 'working') this.working = true;
        else if (event.state !== 'ready') {
          this.working = this.starting = false;
          this.finishTurn();
        }
        this.showBusy();
        return;
      case 'turn_start': {
        this.finishTurn();
        const turn =
          this.turns.find((each) => each.id === event.messageId) ??
          this.turns.find((each) => each.id === null);
        if (!turn) return;
        turn.id = event.messageId;
        turn.queued.hidden = true;
        this.current = turn;
        this.notice.hidden = true;
        return;
      }
      case 'resume': {
        const note = el(
          'div',
          'ai-detail',
          event.ok ? t('지난 대화를 이어 갑니다') : t('지난 대화를 이어 갈 수 없어 새 대화로 시작합니다'),
        );
        // 방금 보낸 말 위에 둔다.
        const last = this.turns[this.turns.length - 1];
        if (last) last.element.before(note);
        else this.log.append(note);
        return;
      }
      case 'dropped':
        for (const turn of this.turns) {
          if (turn.id !== null && event.messageIds.includes(turn.id)) {
            turn.queued.textContent = t('보내지 않았습니다');
            turn.queued.hidden = false;
          }
        }
        return;
      case 'rate_limit':
        this.showUsage(event.window, event.utilization, event.resetsAt);
        return;
      case 'request_closed':
        this.cards.get(event.requestId)?.close();
        return;
      default:
        break;
    }
    const turn = this.turn();
    if (!turn) return;
    switch (event.type) {
      case 'text_delta':
      case 'text': {
        turn.answer ??= { element: el('div', 'ai-answer'), text: '' };
        const { answer } = turn;
        answer.text = event.type === 'text' ? event.text : answer.text + event.text;
        answer.element.replaceChildren(renderMarkdown(answer.text));
        if (!answer.element.isConnected) turn.body.append(answer.element);
        if (event.type === 'text') turn.answer = null;
        break;
      }
      case 'tool_start':
        turn.answer = null;
        this.addStep(turn, event.id, event.name, event.summary);
        break;
      case 'tool_end': {
        const row = this.stepRows.get(event.id);
        const state = event.denied ? 'denied' : event.ok ? 'done' : 'failed';
        if (row) this.setStep(row, state);
        if (event.change) turn.changes.add(event.name, event.summary, event.change);
        break;
      }
      case 'permission_request': {
        // 닫기 요청은 docId로 온다: 탭 이름으로 보여 준다.
        const named =
          event.summary.action === 'discard'
            ? this.tabs.list().find((tab) => tab.docId === event.summary.text)?.record.name
            : undefined;
        const summary = named ? { ...event.summary, text: named } : event.summary;
        this.addCard(
          turn,
          event.requestId,
          permissionCard(event.requestId, event.tool, summary, event.sessionScope),
        );
        break;
      }
      case 'question':
        this.addCard(turn, event.requestId, questionCard(event.requestId, event.questions));
        break;
      case 'result':
        if (event.interrupted) turn.body.append(el('div', 'ai-detail', t('중지했습니다')));
        break;
      case 'error': {
        const card = el('div', 'ai-card ai-error');
        const who = this.flow?.agent ?? this.chosen;
        card.append(iconLine('agent-warning', errorText(event.kind, who), 'ai-card-title'));
        if (event.message) card.append(el('div', 'ai-detail ai-select', event.message));
        if (event.kind === 'signed-out') {
          const { id, command } = who;
          const profile = this.flow ? null : this.profile;
          card.append(
            el(
              'div',
              'ai-detail',
              isWindows
                ? tx('새 창에서 {command} 로그인을 마친 뒤 다시 보내 주세요', { command })
                : tx('Terminal에서 {command} 로그인을 마친 뒤 다시 보내 주세요', { command }),
            ),
          );
          const row = el('div', 'ai-buttons');
          row.append(
            button(
              isWindows ? tx('새 창에서 {command} 열기', { command }) : tx('Terminal에서 {command} 열기', { command }),
              () => void agent.openTerminal(id, profile).catch(() => {}),
              true,
            ),
          );
          card.append(row);
        }
        turn.body.append(card);
        break;
      }
    }
  }

  private finishTurn(): void {
    const turn = this.current;
    if (!turn) return;
    turn.steps.open = false;
    for (const row of turn.steps.querySelectorAll<HTMLElement>('[data-state="running"]')) {
      this.setStep(row, 'failed');
    }
    turn.answer = null;
    this.changes.refresh();
  }

  private addCard(turn: Turn, requestId: string, card: RequestCard): void {
    this.cards.set(requestId, card);
    turn.body.append(card.element);
    // 답해야 할 카드는 패널이 닫혀 있어도 보이게 연다.
    if (this.element.hidden) this.toggle();
    card.element.scrollIntoView({ block: 'nearest' });
  }

  private addStep(turn: Turn, id: string, name: string, summary: ToolSummary): void {
    const row = el('details', 'ai-step');
    const head = el('summary');
    head.append(el('span', 'ai-icon'), el('span', 'ai-step-name', toolLabel(name)), el('span', 'ai-detail'));
    row.append(head, el('div', 'ai-detail ai-select', stepDetail(name, summary) || t('세부 내용 없음')));
    this.setStep(row, 'running');
    this.stepRows.set(id, row);
    turn.steps.append(row);
    turn.stepCount += 1;
    (turn.steps.firstElementChild as HTMLElement).textContent = tx('작업 단계 {n}개', { n: turn.stepCount });
    if (turn.steps.hidden) {
      turn.steps.hidden = false;
      turn.steps.open = true;
    }
  }

  private setStep(row: HTMLElement, state: 'running' | 'done' | 'failed' | 'denied'): void {
    const [icon, label] = {
      running: ['spinner', t('진행 중')],
      done: ['check', t('완료')],
      failed: ['agent-warning', t('실패')],
      denied: ['remove', t('거부됨')],
    }[state];
    row.dataset.state = state;
    const [mark, , text] = row.firstElementChild!.children;
    mark.innerHTML = svg(icon);
    text.textContent = label;
  }

  private showUsage(window: 'five_hour' | 'seven_day', utilization: number, resetsAt: number): void {
    // GLM 한도는 z.ai 모니터 API 값으로 그린다.
    if (this.chosen.id === 'glm') return;
    this.showBar(window, WINDOW_LABELS[window](), utilization * 100, resetsAt / 1000);
  }

  private showBar(key: string, label: string, percentage: number, resetSeconds: number | null): void {
    let row = this.usageRows.get(key);
    if (!row) {
      row = el('span', 'ai-usage-row');
      const bar = el('span', 'ai-usage-bar');
      bar.append(el('span'));
      row.append(el('span'), bar);
      this.usageRows.set(key, row);
      this.usage.append(row);
    }
    const percent = Math.round(Math.min(Math.max(percentage, 0), 100));
    (row.firstElementChild as HTMLElement).textContent = `${label} ${tx('{n} %', { n: percent })}`;
    (row.querySelector('.ai-usage-bar > span') as HTMLElement).style.width = `${percent}%`;
    row.title = resetSeconds ? tx('초기화: {time}', { time: new Date(resetSeconds * 1000).toLocaleString() }) : '';
  }
}
