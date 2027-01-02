// 홈 화면(앱을 켰을 때·문서 탭이 모두 닫혔을 때·"+"): 처음 켠 사람과 다시 온 사람의 두 모습.
// 최근 문서(`recent_list`)로 먼저 그리고, 있는지·첫 쪽 그림·이어 할 사실은 뒤에서 채운다.
// 순수 계산은 home-model.ts, 종이 자리 표시는 home-paper.ts.
import { isWindows, shortcutLabel } from './platform';
import { invoke } from '@tauri-apps/api/core';

import { AGENTS, agent as agentApi, type AgentInfo, type LocalKind, type PickedFile } from './ai-client';
import { notice } from './dialog';
import {
  FORMAT_FILTERS,
  cardTime,
  filterRecents,
  formatOf,
  groupRecents,
  kindLabel,
  relativeTime,
  showDefaultHandlerOffer,
  isDefaultHandler,
  stamp,
  visibleCount,
  type DayGroup,
  type FormatFilter,
  type HandlerStatus,
  type HomeRecord,
  type Relative,
} from './home-model';
import { googleReady } from './google';
import { paperEl, showThumb } from './home-paper';
import { currentLang, t, tx } from './i18n';
import { svg } from './icons';
import { recentList, recentRemove } from './store';
import { TemplateView, templateStrip, type TemplateHooks } from './template-view';
import { catalog, type Template } from './templates';

/** 새로 만들 수 있는 형식. */
export type NewKind = 'hwpx' | 'docx' | 'xlsx' | 'pptx';

export interface HomeFacts {
  page: number | null;
  pages: number | null;
  aiEdits: number;
  session: { agent: string; profile: string | null; updated: number; lastRequest: string | null } | null;
}

export interface HomeHooks {
  startTemplate: TemplateHooks['start'];
  useOwnTemplate(): void;
  open(path: string): void;
  pickAndOpen(): void;
  openGoogle(): void;
  create(kind: NewKind): void;
  /** 이어서 열기(보던 쪽으로)·대화도 함께 열기. */
  resume(record: HomeRecord, facts: HomeFacts | null, withChat: boolean): void;
  ask(text: string, files: PickedFile[]): void;
  /** AI 패널에서 지금 고른 에이전트 이름. */
  agentName(): string;
  agentId(): AgentInfo['id'];
  agentProfile(): string | null;
  openAgentSettings(): void;
  /** 저장하지 못한 문서 목록. 없으면 null. */
  recovery(): HTMLElement | null;
}

/** 처음 보이는 카드 수(두 줄쯤). 넘으면 "모두 보기". */
const FIRST_CARDS = 12;

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text?: string): HTMLElementTagNameMap[K] => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
};

const btn = (label: string, cls: string, icon: string | null, onClick: () => void): HTMLButtonElement => {
  const b = el('button', cls);
  b.type = 'button';
  if (icon) b.innerHTML = svg(icon);
  b.append(el('span', '', label));
  b.addEventListener('click', onClick);
  return b;
};

function relativeText(r: Relative): string {
  switch (r.unit) {
    case 'now':
      return t('방금');
    case 'minutes':
      return tx('{n}분 전', { n: r.n });
    case 'hours':
      return tx('{n}시간 전', { n: r.n });
    case 'yesterday':
      return t('어제');
    case 'days':
      return tx('{n}일 전', { n: r.n });
    case 'date':
      return tx('{m}월 {d}일', { m: r.month, d: r.day });
    case 'time': {
      const d = new Date(2000, 0, 1, r.hour, r.minute);
      return new Intl.DateTimeFormat(currentLang(), { hour: 'numeric', minute: '2-digit' }).format(d);
    }
  }
}

const GROUP_LABEL: Record<DayGroup, () => string> = {
  today: () => t('오늘'),
  yesterday: () => t('어제'),
  week: () => t('이번 주'),
  older: () => t('이전'),
};

const FILTER_LABEL: Record<FormatFilter, () => string> = {
  all: () => t('전체'),
  hwp: () => 'HWP',
  docx: () => 'DOCX',
  xlsx: () => 'XLSX',
  pptx: () => 'PPTX',
  pdf: () => 'PDF',
};

/** 폴더 경로의 끝 세 칸을 " / "로 잇는다. */
function folderLabel(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  parts.pop();
  return parts.slice(-3).join(' / ');
}

/** 보던 곳: "5쪽" · "시트 2" · "슬라이드 3". */
const placeText = (kind: string, n: number): string => {
  const f = formatOf(kind);
  return f === 'xlsx' ? tx('시트 {n}', { n }) : f === 'pptx' ? tx('슬라이드 {n}', { n }) : tx('{n}쪽', { n });
};

/** 전체 수: "10쪽" · "시트 3개" · "슬라이드 12개". */
const countText = (kind: string, n: number): string => {
  const f = formatOf(kind);
  return f === 'xlsx' ? tx('시트 {n}개', { n }) : f === 'pptx' ? tx('슬라이드 {n}개', { n }) : tx('{n}쪽', { n });
};

const NEW_TILES: ReadonlyArray<{ kind: NewKind; edge: string; name: () => string; sub: () => string; subReturning: () => string }> = [
  { kind: 'hwpx', edge: 'hwp', name: () => t('HWP 문서'), sub: () => t('공문, 보고서'), subReturning: () => t('공문, 보고서') },
  { kind: 'docx', edge: 'docx', name: () => t('DOCX 문서'), sub: () => t('Word와 주고받기'), subReturning: () => t('Word에서 열림') },
  { kind: 'xlsx', edge: 'xlsx', name: () => t('XLSX 표'), sub: () => t('계산, 목록'), subReturning: () => t('계산, 목록') },
  { kind: 'pptx', edge: 'pptx', name: () => t('PPTX 발표'), sub: () => t('슬라이드'), subReturning: () => t('슬라이드') },
];

const PAPER_KIND: Record<NewKind, string> = { hwpx: 'hwpx', docx: 'docx', xlsx: 'xlsx', pptx: 'pptx' };

type AgentRow = { id: AgentInfo['id']; name: string; state: 'checking' | 'ready' | 'not-installed' | 'needs-update' | 'no-key' | LocalKind };
/** 처음 켠 화면에 올리는 에이전트(GLM은 키가 있을 때만 끼운다). */
/** 이름표 글자(제품 이름의 머리글자, Codex는 X). */
const LOGO_LETTER: Partial<Record<AgentInfo['id'], string>> = { claude: 'C', codex: 'X', agy: 'A', muse: 'M', glm: 'G', local: 'L' };
const LISTED_AGENTS: ReadonlyArray<AgentInfo['id']> = ['claude', 'codex', 'agy', 'muse'];

export class Home {
  private records: HomeRecord[] = [];
  private gone = new Set<string>();
  private facts = new Map<string, HomeFacts | null>();
  private format: FormatFilter = 'all';
  private query = '';
  private expanded = false;
  private handler: HandlerStatus | null = null;
  private handlerDone = false;
  private agentRows: AgentRow[] = [];
  private attached: PickedFile[] = [];
  private askText = '';
  private urls = new Map<string, string>();
  private freshThumbs = new Set<string>();
  private pending = new Set<string>();
  private observer: IntersectionObserver;
  private menu: HTMLElement | null = null;
  private loaded = false;
  private epoch = 0;
  private agentDot: 'ready' | 'off' | null = null;
  private strip: HTMLElement | null = null;
  /** 템플릿 화면이 떠 있다: 목록이 새로 와도 덮지 않는다. */
  private browsing = false;

  constructor(
    readonly element: HTMLElement,
    private hooks: HomeHooks,
  ) {
    element.setAttribute('aria-label', t('홈'));
    this.observer = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (!e.isIntersecting) continue;
          const target = e.target as HTMLElement;
          this.observer.unobserve(target);
          void this.loadThumb(target);
        }
      },
      { root: element, rootMargin: '200px 0px' },
    );
    document.addEventListener('pointerdown', (e) => {
      if (this.menu && !this.menu.contains(e.target as Node)) this.closeMenu();
    });
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') this.closeMenu();
    });
    element.addEventListener('scroll', () => this.closeMenu());
  }

  // ── 바깥에서 부르는 길 ─────────────────────────
  /** 홈이 앞으로 왔다: 목록을 다시 읽는다. 읽은 목록이 있으면 먼저 그려 둔 채로 바꾼다. */
  async show(): Promise<void> {
    this.browsing = false;
    const epoch = ++this.epoch;
    this.freshThumbs.clear();
    this.handlerDone = false;
    let list: HomeRecord[];
    try {
      list = await recentList();
    } catch {
      list = [];
    }
    if (epoch !== this.epoch) return;
    this.records = list;
    this.loaded = true;
    this.render();
    void this.fill(epoch);
  }

  /** 저장하지 못한 문서 목록이 바뀌었다. */
  redraw(): void {
    this.render();
  }

  /** 제목 표시줄 찾기 칸에서 온 글. */
  setQuery(query: string): void {
    this.query = query;
    if (this.records.length && !this.browsing) this.renderRecent();
  }

  /** 문서를 열거나 저장해 첫 쪽 그림이 바뀌었다(홈이 앞이 아니어도 다음에 다시 읽는다). */
  thumbChanged(id: string): void {
    this.freshThumbs.delete(id);
  }

  // ── 뒤에서 채우기 ──────────────────────────────
  private async fill(epoch: number): Promise<void> {
    if (this.records.length === 0) {
      void this.loadFirstRun(epoch);
      return;
    }
    const exists = await invoke<boolean[]>('home_exists', { paths: this.records.map((r) => r.path) }).catch(
      () => null,
    );
    if (epoch !== this.epoch) return;
    if (exists) {
      this.gone = new Set(this.records.filter((_, i) => !exists[i]).map((r) => r.id));
      this.render();
    }
    const resume = this.resumeRecord();
    if (resume) {
      const facts = await invoke<HomeFacts>('home_facts', { id: resume.id, path: resume.path }).catch(() => null);
      if (epoch !== this.epoch) return;
      this.facts.set(resume.id, facts);
      this.renderResume();
    }
    this.checkAgentDot(epoch);
  }

  private async loadFirstRun(epoch: number): Promise<void> {
    this.handler = await invoke<HandlerStatus>('default_handler_status').catch(() => null);
    if (epoch !== this.epoch) return;
    this.renderHeroActions();
    const ids = LISTED_AGENTS;
    this.agentRows = ids.map((id) => ({ id, name: AGENTS.find((a) => a.id === id)?.name ?? id, state: 'checking' as const }));
    this.renderAgents();
    await Promise.all(
      this.agentRows.map(async (row) => {
        const status = await agentApi.status(row.id).catch(() => null);
        if (epoch !== this.epoch) return;
        row.state = status ? status.state === 'ready' ? 'ready' : status.state : 'not-installed';
        this.renderAgents();
      }),
    );
    // GLM은 키를 넣어 둔 사람에게만 보인다.
    const glm = await agentApi.status('glm').catch(() => null);
    if (epoch !== this.epoch || glm?.state !== 'ready') return;
    this.agentRows.push({ id: 'glm', name: 'GLM', state: 'ready' });
    this.renderAgents();
  }

  private checkAgentDot(epoch: number): void {
    void agentApi
      .status(this.hooks.agentId(), this.hooks.agentProfile())
      .then((s) => {
        if (epoch !== this.epoch) return;
        this.agentDot = s.state === 'ready' ? 'ready' : 'off';
        this.element.querySelector('.agent-chip')?.classList.toggle('off', this.agentDot === 'off');
      })
      .catch(() => {});
  }

  /** 첫 쪽 그림을 읽는다(보이는 카드만). 읽은 그림은 이번에 한 번만 다시 받는다. */
  private async loadThumb(well: HTMLElement): Promise<void> {
    const id = well.dataset.id;
    if (!id || this.freshThumbs.has(id) || this.pending.has(id)) return;
    this.pending.add(id);
    try {
      const bytes = await invoke<ArrayBuffer>('home_thumb_read', { id });
      // 빈 것은 암호 문서다.
      const url = bytes.byteLength ? URL.createObjectURL(new Blob([bytes], { type: 'image/png' })) : '';
      const old = this.urls.get(id);
      this.urls.set(id, url);
      if (old) URL.revokeObjectURL(old);
      this.freshThumbs.add(id);
      this.applyImage(id, url);
    } catch {
      // 아직 그림이 없는 문서: 자리 표시를 그대로 둔다.
      this.freshThumbs.add(id);
    } finally {
      this.pending.delete(id);
    }
  }

  private applyImage(id: string, url: string): void {
    for (const well of this.element.querySelectorAll<HTMLElement>('[data-id]')) {
      if (well.dataset.id !== id) continue;
      const paper = well.querySelector<HTMLElement>('.paper');
      if (paper) showThumb(paper, url);
    }
  }

  // ── 그리기 ─────────────────────────────────────
  private render(): void {
    this.closeMenu();
    this.observer.disconnect();
    if (!this.loaded || this.browsing) return;
    this.element.classList.toggle('first-run', this.records.length === 0);
    const main = this.records.length === 0 ? this.firstRun() : this.returning();
    const recovery = this.hooks.recovery();
    if (recovery) main.prepend(recovery);
    this.element.replaceChildren(main);
    if (this.records.length) {
      this.renderResume();
      this.renderRecent();
    }
  }

  // 처음 켠 사람 ─────────────────────────────────
  private firstRun(): HTMLElement {
    const root = el('main', 'home-main first');
    const hero = el('section', 'hero');
    const copy = el('div');
    const h1 = el('h1');
    h1.append(t('HWP도, DOCX·XLSX·PPTX도'), document.createElement('br'), t('이 창 하나에서 열고 고칩니다'));
    copy.append(
      h1,
      el('p', 'lede', t(isWindows ? '받은 문서를 바로 열어 고치고, 원래 형식 그대로 저장합니다. 쓰고 있는 AI 코딩 플랜으로 문서 작성도 맡길 수 있습니다. 직접 맡기거나 올리지 않으면 문서는 이 컴퓨터 밖으로 나가지 않습니다.' : '받은 문서를 바로 열어 고치고, 원래 형식 그대로 저장합니다. 쓰고 있는 AI 코딩 플랜으로 문서 작성도 맡길 수 있습니다. 직접 맡기거나 올리지 않으면 문서는 이 Mac 밖으로 나가지 않습니다.')),
    );
    const actions = el('div', 'hero-actions');
    actions.id = 'hero-actions';
    copy.append(actions);
    hero.append(copy, this.dropZone());
    const lower = el('div', 'lower');
    const create = el('section', 'panel');
    create.append(el('h2', '', t('새로 만들기')), el('p', 'sub', t('빈 문서로 시작합니다. 저장할 때 위치를 고릅니다.')));
    const row = el('div', 'new-row');
    for (const tile of NEW_TILES) {
      const b = el('button', 'nt');
      b.type = 'button';
      const paper = paperEl(PAPER_KIND[tile.kind]);
      paper.classList.add('blank');
      const edge = paper.querySelector('.edge');
      paper.replaceChildren(...(edge ? [edge] : []));
      b.append(paper, el('b', '', tile.name()), el('small', '', tile.sub()));
      b.addEventListener('click', () => this.hooks.create(tile.kind));
      row.append(b);
    }
    create.append(row);
    const ai = el('section', 'panel');
    ai.append(
      el('h2', '', t('AI와 함께 쓰기')),
      el('p', 'sub', t(isWindows ? '이 컴퓨터에 설치된 AI 도구를 찾았습니다. 이미 가입한 플랜으로 씁니다.' : '이 Mac에 설치된 AI 도구를 찾았습니다. 이미 가입한 플랜으로 씁니다.')),
    );
    const agents = el('div', 'agents');
    agents.id = 'home-agents';
    ai.append(agents, el('p', 'try', t('문서를 연 뒤 오른쪽 AI 창에 이렇게 적어 보세요: “이 제안요청서로 제안서 초안을 써 줘”')));
    lower.append(create, ai);
    root.append(hero, this.templates(), lower);
    queueMicrotask(() => {
      this.renderHeroActions();
      this.renderAgents();
    });
    return root;
  }

  /** 템플릿 줄. 목록을 아직 못 받았으면 다음에 그릴 때 다시 받는다. */
  private templates(): HTMLElement {
    if (!this.strip || this.strip.hidden) this.strip = templateStrip((one) => void this.openTemplates(one));
    return this.strip;
  }

  private async openTemplates(one: Template | null): Promise<void> {
    const list = await catalog();
    if (!list) return;
    const view = new TemplateView(list, {
      start: this.hooks.startTemplate,
      useOwn: this.hooks.useOwnTemplate,
      agentName: this.hooks.agentName,
      close: () => void this.show(),
    });
    this.browsing = true;
    this.closeMenu();
    this.element.classList.remove('first-run');
    this.element.replaceChildren(view.element);
    this.element.scrollTo(0, 0);
    if (one) view.detail(one);
    else view.gallery();
  }

  private dropZone(): HTMLElement {
    const drop = el('div', 'drop');
    drop.setAttribute('aria-label', t('여기로 끌어 놓기'));
    const stack = el('div', 'stack');
    ['pdf', 'docx', 'hwpx', 'xlsx', 'pptx'].forEach((kind, i) => {
      const paper = paperEl(kind);
      paper.classList.add(`s${i + 1}`);
      stack.append(paper);
    });
    const tags = el('div', 'tags');
    for (const [cls, label] of [
      ['hwp', 'HWP, HWPX'],
      ['docx', 'DOCX'],
      ['xlsx', 'XLSX'],
      ['pptx', 'PPTX'],
      ['pdf', 'PDF'],
    ] as const) {
      tags.append(el('span', `fmt f-${cls}`, label));
    }
    const cap = el('div', 'drop-cap');
    cap.append(el('b', '', t('문서를 여기로 끌어 놓으세요.')), ` ${t('여러 개를 한꺼번에 놓으면 탭으로 열립니다.')}`);
    drop.append(stack, tags, cap);
    return drop;
  }

  /** "파일 열기"와 기본 앱 안내(이미 이 앱이면 안내를 뺀다). */
  private renderHeroActions(): void {
    const box = this.element.querySelector<HTMLElement>('#hero-actions');
    if (!box) return;
    const open = btn(t('파일 열기'), 'btn primary big', 'folder', () => this.hooks.pickAndOpen());
    open.append(el('kbd', '', shortcutLabel('⌘O')));
    box.replaceChildren(open);
    if (googleReady()) box.append(btn(t('구글 문서 열기'), 'btn big', null, () => this.hooks.openGoogle()));
    if (this.handlerDone) {
      const ok = el('span', 'handler-ok');
      ok.innerHTML = svg('check');
      ok.append(el('span', '', t('이제 HWP 파일을 두 번 누르면 이 앱으로 열립니다')));
      box.append(ok);
    } else if (showDefaultHandlerOffer(this.handler)) {
      const label = t(isWindows ? 'Windows 설정에서 기본 앱 고르기' : 'HWP 파일이 이 앱으로 열리게 하기');
      const b = btn(label, 'btn big', null, () => void this.setHandler(b));
      box.append(b);
    }
  }

  private async setHandler(button: HTMLButtonElement): Promise<void> {
    if (isWindows) {
      // 설정 앱에서 고른 뒤 이 창으로 돌아오면 상태를 다시 읽는다.
      await invoke('default_handler_set').catch(() => notice(t('Windows 설정을 열지 못했습니다')));
      window.addEventListener('focus', () => void this.recheckHandler(), { once: true });
      return;
    }
    button.disabled = true;
    button.firstElementChild!.textContent = t('설정하는 중');
    try {
      this.handler = await invoke<HandlerStatus>('default_handler_set');
    } catch {
      this.handler = await invoke<HandlerStatus>('default_handler_status').catch(() => this.handler);
    }
    if (isDefaultHandler(this.handler)) this.handlerDone = true;
    else notice(t('설정하지 못했습니다. Finder에서 HWP 파일의 정보 가져오기로 바꿔 주세요'));
    this.renderHeroActions();
  }

  private async recheckHandler(): Promise<void> {
    this.handler = await invoke<HandlerStatus>('default_handler_status').catch(() => this.handler);
    if (isDefaultHandler(this.handler)) this.handlerDone = true;
    this.renderHeroActions();
  }

  private renderAgents(): void {
    const box = this.element.querySelector<HTMLElement>('#home-agents');
    if (!box) return;
    box.replaceChildren(
      ...this.agentRows.map((row) => {
        const missing = row.state === 'not-installed';
        const line = el(missing ? 'button' : 'div', `ag${missing ? ' link' : ''}`);
        if (line instanceof HTMLButtonElement) {
          line.type = 'button';
          line.title = t('설치 방법과 연결 설정 열기');
          line.addEventListener('click', () => this.hooks.openAgentSettings());
        }
        const logo = el('span', 'logo', LOGO_LETTER[row.id] ?? row.name.slice(0, 1).toUpperCase());
        const state = el('span', `st${row.state === 'ready' ? '' : ' off'}`);
        state.append(el('i'), agentStateText(row.state));
        line.append(logo, el('b', '', row.name), state);
        return line;
      }),
    );
  }

  // 다시 온 사람 ─────────────────────────────────
  private returning(): HTMLElement {
    const root = el('main', 'home-main returning');
    const top = el('div', 'top');
    const resume = el('section', 'resume');
    resume.id = 'home-resume';
    resume.setAttribute('aria-label', t('이어서 하기'));
    const side = el('div', 'side');
    const create = el('section', 'new');
    create.setAttribute('aria-label', t('새로 만들기'));
    create.append(el('h3', '', t('새로 만들기')));
    const grid = el('div', 'new-grid');
    for (const tile of NEW_TILES) {
      const b = el('button', 'nt');
      b.type = 'button';
      const sheetlet = el('span', `sheetlet${tile.kind === 'pptx' ? ' wide' : ''}`);
      sheetlet.append(el('i', `e-${tile.edge}`));
      const tx2 = el('span', 'tx');
      tx2.append(el('b', '', tile.name()), el('small', '', tile.subReturning()));
      b.append(sheetlet, tx2);
      b.addEventListener('click', () => this.hooks.create(tile.kind));
      grid.append(b);
    }
    create.append(grid);
    const open = el('button', 'open');
    open.type = 'button';
    open.innerHTML = svg('folder');
    const text = el('span');
    text.append(el('b', '', t('파일 열기')), t('여기로 끌어 놓아도 열립니다'));
    open.append(text, el('kbd', '', shortcutLabel('⌘O')));
    open.addEventListener('click', () => this.hooks.pickAndOpen());
    side.append(create, open);
    if (googleReady()) side.append(btn(t('구글 문서 열기'), 'btn', null, () => this.hooks.openGoogle()));
    top.append(resume, side);
    root.append(top, this.askBar(), this.templates(), this.recentSection());
    return root;
  }

  /** 이어서 하기 카드: 가장 최근 문서 중 아직 있는 것. */
  private resumeRecord(): HomeRecord | null {
    return this.records.find((r) => !this.gone.has(r.id)) ?? null;
  }

  private renderResume(): void {
    const box = this.element.querySelector<HTMLElement>('#home-resume');
    if (!box) return;
    const rec = this.resumeRecord();
    box.hidden = rec === null;
    box.parentElement?.classList.toggle('no-resume', rec === null);
    if (!rec) return;
    const facts = this.facts.get(rec.id) ?? null;
    const well = el('div', 'r-paper');
    well.dataset.id = rec.id;
    well.append(paperEl(rec.kind));
    const url = this.urls.get(rec.id);
    if (url !== undefined) showThumb(well.querySelector('.paper') as HTMLElement, url);
    const body = el('div', 'r-body');
    body.append(el('div', 'r-kicker', t('마지막으로 쓰던 문서')), el('div', 'r-name', rec.name));
    const path = el('div', 'r-path');
    const fmt = el('span', `fmt f-${formatOf(rec.kind) ?? 'none'}`, kindLabel(rec.kind));
    const folder = el('span', 'r-folder');
    folder.innerHTML = svg('folder');
    folder.append(folderLabel(rec.path));
    folder.title = rec.path;
    path.append(fmt, folder);
    body.append(path);
    const list = el('div', 'r-facts');
    const fact = (value: string, label: string): void => {
      const f = el('div');
      f.append(el('b', '', value), el('span', '', label));
      list.append(f);
    };
    const now = Date.now();
    fact(relativeText(relativeTime(stamp(rec), now)), rec.savedAt ? t('저장') : t('연 때'));
    if (facts?.page) {
      fact(
        placeText(rec.kind, facts.page),
        facts.pages ? tx('보던 곳 (전체 {n})', { n: countText(rec.kind, facts.pages) }) : t('보던 곳'),
      );
    }
    if (facts && facts.aiEdits > 0) fact(tx('고침 {n}건', { n: facts.aiEdits }), t('AI가 한 일'));
    body.append(list);
    if (facts?.session) {
      const ai = el('div', 'r-ai');
      ai.innerHTML = svg('sparkle');
      const text = el('div');
      const name = AGENTS.find((a) => a.id === facts.session!.agent)?.name ?? facts.session.agent;
      text.append(tx('{agent} 대화가 남아 있습니다.', { agent: name }));
      if (facts.session.lastRequest) {
        text.append(` ${t('마지막 요청:')} `, el('q', '', facts.session.lastRequest));
      }
      ai.append(text);
      body.append(ai);
    }
    const actions = el('div', 'r-actions');
    actions.append(btn(t('이어서 열기'), 'btn primary', 'arrow-right', () => this.hooks.resume(rec, facts, false)));
    if (facts?.session) actions.append(btn(t('대화도 함께 열기'), 'btn', null, () => this.hooks.resume(rec, facts, true)));
    actions.append(btn(t(isWindows ? '파일 탐색기에서 보기' : 'Finder에서 보기'), 'btn', null, () => this.reveal(rec)));
    body.append(actions);
    box.replaceChildren(well, body);
    if (url === undefined) this.observer.observe(well);
  }

  private askBar(): HTMLElement {
    const wrap = el('div', 'ask-wrap');
    const bar = el('div', 'ask');
    bar.innerHTML = svg('sparkle');
    const input = el('input', 'ask-input');
    input.type = 'text';
    input.value = this.askText;
    input.placeholder = t('AI에게 맡길 일을 적어 보세요. 예: 받은 제안요청서로 제안서 초안을 써 줘');
    input.setAttribute('aria-label', t('AI에게 맡길 일'));
    input.addEventListener('input', () => (this.askText = input.value));
    input.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
      e.preventDefault();
      const text = input.value.trim();
      if (!text && this.attached.length === 0) return;
      const files = this.attached;
      this.attached = [];
      this.askText = '';
      input.value = '';
      this.renderChips();
      this.hooks.ask(text, files);
    });
    const chip = el('span', `agent-chip${this.agentDot === 'off' ? ' off' : ''}`);
    chip.append(el('i'), this.hooks.agentName());
    const attach = btn(t('파일 붙이기'), 'btn', null, () => {
      void agentApi.pickAttachments().then((files) => {
        for (const f of files) {
          if (f.problem) notice(tx('{name}: 첨부하지 못합니다', { name: f.name }));
          else if (!this.attached.some((o) => o.path === f.path)) this.attached.push(f);
        }
        this.renderChips();
      });
    });
    attach.classList.add('attach');
    bar.append(input, chip, attach);
    const chips = el('div', 'ask-chips');
    chips.id = 'ask-chips';
    wrap.append(bar, chips);
    queueMicrotask(() => this.renderChips());
    return wrap;
  }

  private renderChips(): void {
    const box = this.element.querySelector<HTMLElement>('#ask-chips');
    if (!box) return;
    box.hidden = this.attached.length === 0;
    box.replaceChildren(
      ...this.attached.map((file) => {
        const chip = el('span', 'ask-chip');
        chip.innerHTML = svg('paperclip');
        chip.append(el('span', '', file.name));
        const drop = el('button', 'chip-x');
        drop.type = 'button';
        drop.title = t('빼기');
        drop.setAttribute('aria-label', `${file.name}: ${t('빼기')}`);
        drop.innerHTML = svg('close');
        drop.addEventListener('click', () => {
          this.attached = this.attached.filter((o) => o !== file);
          this.renderChips();
        });
        chip.append(drop);
        return chip;
      }),
    );
  }

  private recentSection(): HTMLElement {
    const section = el('section', 'recent');
    section.setAttribute('aria-label', t('최근 문서'));
    const head = el('div', 'r-head');
    head.id = 'home-rhead';
    const body = el('div');
    body.id = 'home-cards';
    section.append(head, body);
    return section;
  }

  private renderRecent(): void {
    const head = this.element.querySelector<HTMLElement>('#home-rhead');
    const body = this.element.querySelector<HTMLElement>('#home-cards');
    if (!head || !body) return;
    const found = filterRecents(this.records, this.format, this.query);
    const shown = visibleCount(found, this.expanded, FIRST_CARDS);
    // 머리줄(형식 거르기·모두 보기)
    const seg = el('div', 'seg');
    seg.setAttribute('role', 'group');
    for (const f of FORMAT_FILTERS) {
      const b = el('button', f === this.format ? 'on' : '', FILTER_LABEL[f]());
      b.type = 'button';
      b.setAttribute('aria-pressed', String(f === this.format));
      b.addEventListener('click', () => {
        this.format = f;
        this.expanded = false;
        this.renderRecent();
      });
      seg.append(b);
    }
    head.replaceChildren(el('h3', '', t('최근 문서')), seg);
    if (found.length > FIRST_CARDS) {
      const more = el('button', 'more', this.expanded ? t('접기') : tx('{n}개 모두 보기', { n: found.length }));
      more.type = 'button';
      more.addEventListener('click', () => {
        this.expanded = !this.expanded;
        this.renderRecent();
      });
      head.append(more);
    }
    // 카드(날짜 묶음)
    this.observer.disconnect();
    this.closeMenu();
    if (found.length === 0) {
      body.replaceChildren(el('p', 'none-found', this.query.trim() ? t('찾는 이름의 문서가 없습니다') : t('이 형식의 최근 문서가 없습니다')));
      return;
    }
    const now = Date.now();
    const keep = new Set(shown.map((r) => r.id));
    const nodes: HTMLElement[] = [];
    for (const { group, records } of groupRecents(found, now)) {
      const inShown = records.filter((r) => keep.has(r.id));
      if (inShown.length === 0) continue;
      nodes.push(el('div', 'group', GROUP_LABEL[group]()));
      const grid = el('div', 'cards');
      grid.append(...inShown.map((rec) => this.card(rec, now)));
      nodes.push(grid);
    }
    body.replaceChildren(...nodes);
  }

  private card(rec: HomeRecord, now: number): HTMLElement {
    const missing = this.gone.has(rec.id);
    const card = el('button', `card${missing ? ' missing' : ''}`);
    card.type = 'button';
    const well = el('div', 'well');
    well.dataset.id = rec.id;
    const paper = paperEl(rec.kind);
    well.append(paper);
    const url = this.urls.get(rec.id);
    if (url !== undefined) showThumb(paper, url);
    else this.observer.observe(well);
    const meta = el('div', 'mt');
    meta.append(el('span', `fmt f-${formatOf(rec.kind) ?? 'none'}`, kindLabel(rec.kind)));
    meta.append(missing ? t('파일을 찾을 수 없음') : relativeText(cardTime(stamp(rec), now)));
    const name = el('div', 'nm', rec.name);
    name.title = rec.path;
    const text = el('div');
    text.append(name, meta);
    card.append(well, text);
    card.addEventListener('click', () => {
      if (missing) notice(t('파일을 찾을 수 없음'));
      else this.hooks.open(rec.path);
    });
    card.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      this.openMenu(rec, missing, e.clientX, e.clientY);
    });
    return card;
  }

  // 오른쪽 단추 메뉴 ─────────────────────────────
  private openMenu(rec: HomeRecord, missing: boolean, x: number, y: number): void {
    this.closeMenu();
    const menu = el('div', 'home-menu');
    menu.setAttribute('role', 'menu');
    const item = (label: string, run: () => void, disabled = false): void => {
      const b = el('button', '', label);
      b.type = 'button';
      b.setAttribute('role', 'menuitem');
      b.disabled = disabled;
      b.addEventListener('click', () => {
        this.closeMenu();
        run();
      });
      menu.append(b);
    };
    item(t('열기'), () => this.hooks.open(rec.path), missing);
    item(t(isWindows ? '파일 탐색기에서 보기' : 'Finder에서 보기'), () => this.reveal(rec), missing);
    item(t('목록에서 빼기'), () => void this.removeRecent(rec));
    document.body.append(menu);
    const w = menu.offsetWidth;
    const h = menu.offsetHeight;
    menu.style.left = `${Math.max(4, Math.min(x, window.innerWidth - w - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(y, window.innerHeight - h - 4))}px`;
    this.menu = menu;
    (menu.querySelector('button:not(:disabled)') as HTMLElement | null)?.focus();
  }

  private closeMenu(): void {
    this.menu?.remove();
    this.menu = null;
  }

  private reveal(rec: HomeRecord): void {
    void invoke('home_reveal', { path: rec.path }).catch(() => notice(t('파일을 찾을 수 없음')));
  }

  private async removeRecent(rec: HomeRecord): Promise<void> {
    try {
      await recentRemove(rec.id);
    } catch {
      notice(t('목록에서 빼지 못했습니다'));
      return;
    }
    await this.show();
  }
}

function agentStateText(state: AgentRow['state']): string {
  switch (state) {
    case 'checking':
      return t('확인 중');
    case 'ready':
      return t('바로 쓸 수 있음');
    case 'not-installed':
      return t('설치 안 됨');
    case 'needs-update':
      return t('업데이트 필요');
    case 'no-key':
      return t('키가 필요함');
    default:
      return t('설정을 확인해 주세요');
  }
}
