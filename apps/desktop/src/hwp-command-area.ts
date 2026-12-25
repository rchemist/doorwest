// HWP 명령 영역: 큰 아이콘 도구 상자 + 서식 막대(목업 Main.dc.html).
// 모든 단추는 명령 표(commands.ts)의 studioId로 studio에 닿는다 —
// 표에 studioId가 없는 항목(맞춤법·개인정보·메모)은 만들지 않고 숨긴다.
// 서식 막대 표시는 format-state-v1(서버: getFormatState + onFormatChanged)으로
// 따라간다. SDK가 닿지 않으면 막대 값은 비어 둔다.
import {
  HWP_FORMAT_TOGGLES,
  HWP_FORMAT_VALUES,
  HWP_TOOLBOX,
  type AppCommand,
} from './commands';
import type { CommandArea, HwpCommandAreaHooks } from './command-area';
import type { HwpEditor } from './hwp-editor';
import { EMPTY_FORMAT_STATE, formatStateStudio, listStudio, type StudioFormatState } from './hwp-sdk';
import { svg } from './icons';
import { t } from './i18n';
import type { Tab } from './tabs';

/** 서식 토글 id → 상태 읽기. */
function toggleOn(cmd: AppCommand, s: StudioFormatState): boolean {
  switch (cmd.id) {
    case 'bold':
      return s.bold;
    case 'italic':
      return s.italic;
    case 'underline':
      return s.underline;
    case 'strike':
      return s.strikethrough;
    case 'align-justify':
      return s.align === 'justify';
    case 'align-left':
      return s.align === 'left';
    case 'align-center':
      return s.align === 'center';
    case 'align-right':
      return s.align === 'right';
    case 'bullet':
      return s.bullet;
    case 'numbering':
      return s.numbering;
    default:
      return false;
  }
}

/** 서식 값 상자 표시 글. 없으면 빈 칸(값 모름). */
function valueText(cmd: AppCommand, s: StudioFormatState): string {
  switch (cmd.id) {
    case 'style':
      return s.styleName ?? '';
    case 'font':
      return s.fontFamily ?? '';
    case 'font-size':
      return s.fontSizePt === null ? '' : trimPt(s.fontSizePt);
    case 'text-color':
      return '';
    case 'highlight':
      return '';
    case 'line-spacing':
      return s.lineSpacing === null ? '' : `${Math.round(s.lineSpacing)} %`;
    default:
      return '';
  }
}

function trimPt(pt: number): string {
  const s = String(Math.round(pt * 10) / 10);
  return s.endsWith('.0') ? s.slice(0, -2) : s;
}

export class HwpCommandArea implements CommandArea {
  readonly element: HTMLElement;
  private toolboxEl: HTMLElement;
  private formatEl: HTMLElement;
  private hooks: HwpCommandAreaHooks;
  private tab: Tab | null = null;
  /** 몇 번째 그리기인가. 같은 탭으로 다시 불려도 앞의 것은 버린다(단추가 두 벌 깔리지 않게). */
  private drawing = 0;
  private offFormat: (() => void) | null = null;
  private offContent: (() => void) | null = null;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;
  private enabledTimer: ReturnType<typeof setTimeout> | null = null;
  private toolBtns: Array<{ cmd: AppCommand; btn: HTMLButtonElement }> = [];
  private toggleBtns: Array<{ cmd: AppCommand; btn: HTMLButtonElement }> = [];
  private valueBoxes: Array<{ cmd: AppCommand; el: HTMLButtonElement; label: HTMLElement }> = [];
  private valueSwatches: Array<{ cmd: AppCommand; sw: HTMLElement }> = [];

  constructor(hooks: HwpCommandAreaHooks) {
    this.hooks = hooks;
    this.element = document.createElement('div');
    this.element.className = 'cmd-area';
    this.element.hidden = true;
    this.toolboxEl = document.createElement('div');
    this.toolboxEl.className = 'toolbox';
    this.formatEl = document.createElement('div');
    this.formatEl.className = 'formatbar';
    this.element.append(this.toolboxEl, this.formatEl);
    // 단추를 눌러도 초점을 문서에 남긴다. 옮겨 가면 이어서 친 글자가 문서에 들어가지 않는다.
    this.element.addEventListener('mousedown', (e) => e.preventDefault());
  }

  setTab(tab: Tab | null): void {
    this.unsubscribe();
    this.tab = tab;
    this.drawing += 1;
    const editor = tab?.editor as HwpEditor | undefined;
    const isHwp = tab !== null && typeof editor?.runCommand === 'function';
    this.toolboxEl.replaceChildren();
    this.formatEl.replaceChildren();
    this.toolBtns = [];
    this.toggleBtns = [];
    this.valueBoxes = [];
    this.valueSwatches = [];
    this.element.hidden = !isHwp;
    if (!isHwp || !tab || !editor) return;
    void this.build(editor);
  }

  destroy(): void {
    this.unsubscribe();
    this.element.remove();
  }

  /** 단추 사용 가능 여부를 다시 읽는다(편집·캐럿 이동 뒤, 몰아서 한 번). */
  refresh(): void {
    if (this.enabledTimer !== null) clearTimeout(this.enabledTimer);
    this.enabledTimer = setTimeout(() => {
      this.enabledTimer = null;
      const tab = this.tab;
      const studio = this.editor()?.studioInstance;
      if (!tab || !studio) return;
      void listStudio(studio).then((available) => {
        if (this.tab !== tab || available.size === 0) return;
        for (const { cmd, btn } of this.toolBtns) {
          if (cmd.studioId) btn.disabled = available.get(cmd.studioId) === false;
        }
        for (const { cmd, el } of this.valueBoxes) {
          if (cmd.studioId) el.disabled = available.get(cmd.studioId) === false;
        }
      });
    }, 150);
  }

  private unsubscribe(): void {
    this.offFormat?.();
    this.offFormat = null;
    this.offContent?.();
    this.offContent = null;
    if (this.enabledTimer !== null) {
      clearTimeout(this.enabledTimer);
      this.enabledTimer = null;
    }
    if (this.refreshTimer !== null) {
      clearTimeout(this.refreshTimer);
      this.refreshTimer = null;
    }
  }

  private editor(): HwpEditor | null {
    return (this.tab?.editor as HwpEditor | undefined) ?? null;
  }

  private async build(editor: HwpEditor): Promise<void> {
    const mine = this.drawing;
    const studio = editor.studioInstance;
    // 명령 목록에 없는 id는 숨긴다(죽은 단추 금지). 목록을 못 읽으면 studioId가
    // 있는 것만 깔고, 실패한 자리는 비활성으로 둔다.
    const available = studio ? await listStudio(studio) : new Map<string, boolean>();
    if (this.drawing !== mine) return; // 탭이 바뀌었거나 다시 그리기 시작했으면 버린다.

    // ── 도구 상자 ──
    // 묶음: 저장·인쇄·PDF | 오려두기·복사·붙이기·모양복사 | 글자 모양·문단 모양 |
    // 표·그림·글상자·도형·각주·하이퍼링크 | 쪽번호·머리말·꼬리말·편집용지 | 조판 부호·찾기 |
    // (맞춤법·개인정보·메모 숨김) | 되돌리기·다시실행. 나머지 기능은 위 메뉴 줄에 있다.
    // 스프링을 되돌리기 앞에 두어 실행 취소 묶음이 오른쪽에 붙는다(목업과 같은 자리).
    const SEPS = new Set(['cut', 'char-shape', 'insert-table', 'insert-page-number', 'ctrl-mark', 'undo']);
    for (const cmd of HWP_TOOLBOX) {
      if (!cmd.studioId && !cmd.id.startsWith('app:')) continue; // 명령 없는 항목 숨김
      if (cmd.studioId && available.size > 0 && !available.has(cmd.studioId)) continue;
      if (SEPS.has(cmd.id) && this.toolboxEl.childElementCount > 0) {
        if (cmd.id === 'undo') {
          const spring = document.createElement('span');
          spring.className = 'tb-spring';
          this.toolboxEl.append(spring);
        }
        this.toolboxEl.append(sep());
      }
      const btn = this.toolButton(cmd);
      this.toolboxEl.append(btn);
      this.toolBtns.push({ cmd, btn });
      btn.addEventListener('click', () => this.runTool(cmd));
      if (cmd.studioId && available.get(cmd.studioId) === false) btn.disabled = true;
    }

    // ── 서식 막대 ──
    const isColor = (c: AppCommand) => c.id === 'text-color' || c.id === 'highlight';
    for (const cmd of HWP_FORMAT_VALUES) {
      if (isColor(cmd)) continue; // 색은 글자 단추 묶음 뒤에 "가" 단추로 둔다(목업).
      if (cmd.studioId && available.size > 0 && !available.has(cmd.studioId)) continue;
      const box = this.valueBox(cmd);
      this.formatEl.append(box.el);
      if (cmd.studioId && available.get(cmd.studioId) === false) box.el.disabled = true;
    }
    this.formatEl.append(sep());
    for (const cmd of HWP_FORMAT_TOGGLES.slice(0, 4)) {
      if (cmd.studioId && available.size > 0 && !available.has(cmd.studioId)) continue;
      const btn = this.toggleButton(cmd);
      this.formatEl.append(btn);
    }
    for (const cmd of HWP_FORMAT_VALUES.filter(isColor)) {
      if (cmd.studioId && available.size > 0 && !available.has(cmd.studioId)) continue;
      this.formatEl.append(this.colorButton(cmd));
    }
    this.formatEl.append(sep());
    for (const cmd of HWP_FORMAT_TOGGLES.slice(4, 8)) {
      if (cmd.studioId && available.size > 0 && !available.has(cmd.studioId)) continue;
      const btn = this.toggleButton(cmd);
      this.formatEl.append(btn);
    }
    this.formatEl.append(sep());
    for (const cmd of HWP_FORMAT_TOGGLES.slice(8)) {
      if (cmd.studioId && available.size > 0 && !available.has(cmd.studioId)) continue;
      const btn = this.toggleButton(cmd);
      this.formatEl.append(btn);
    }

    // 서식 표시 구독 + 첫 읽기.
    this.offFormat = editor.onFormatChanged((state) => {
      this.showFormat(state);
      this.refresh();
    });
    // 개체를 옮기면 서식은 그대로여도 되돌리기를 쓸 수 있게 된다.
    this.offContent = editor.onContentChanged(() => this.refresh());
    const shell = await editor.readShellState();
    if (this.drawing !== mine) return;
    this.showFormat(shell.format ?? EMPTY_FORMAT_STATE);
  }

  private toolButton(cmd: AppCommand): HTMLButtonElement {
    const btn = document.createElement('button');
    btn.className = 'tb-big';
    btn.type = 'button';
    const label = t(cmd.label);
    btn.title = label;
    btn.setAttribute('aria-label', label);
    btn.innerHTML = `${svg(cmd.icon)}<span>${label}</span>`;
    return btn;
  }

  /** 글자 색·형광펜: "가" 글자 + 현재 색(목업). 누르면 글자 모양 대화상자. */
  private colorButton(cmd: AppCommand): HTMLButtonElement {
    const btn = document.createElement('button');
    btn.className = 'fmt-btn';
    btn.type = 'button';
    const label = t(cmd.label);
    btn.title = label;
    btn.setAttribute('aria-label', label);
    const glyph = document.createElement('span');
    glyph.className = 'fmt-glyph';
    glyph.textContent = '가';
    if (cmd.id === 'text-color') {
      const wrap = document.createElement('span');
      wrap.className = 'fmt-color';
      const bar = document.createElement('span');
      bar.className = 'fmt-color-bar';
      wrap.append(glyph, bar);
      btn.append(wrap);
      this.valueSwatches.push({ cmd, sw: bar });
    } else {
      glyph.classList.add('fmt-mark');
      btn.append(glyph);
      this.valueSwatches.push({ cmd, sw: glyph });
    }
    btn.addEventListener('click', () => this.runTool(cmd));
    return btn;
  }

  private toggleButton(cmd: AppCommand): HTMLButtonElement {
    const btn = document.createElement('button');
    btn.className = 'fmt-btn';
    btn.type = 'button';
    const label = t(cmd.label);
    btn.title = label;
    btn.setAttribute('aria-label', label);
    if (cmd.icon === 'bold') {
      btn.innerHTML = `<span class="fmt-glyph" style="font-weight:700">가</span>`;
    } else if (cmd.icon === 'italic') {
      btn.innerHTML = `<span class="fmt-glyph" style="font-style:italic">가</span>`;
    } else if (cmd.icon === 'underline') {
      btn.innerHTML = `<span class="fmt-glyph" style="text-decoration:underline">가</span>`;
    } else if (cmd.icon === 'strike') {
      btn.innerHTML = `<span class="fmt-glyph" style="text-decoration:line-through">가</span>`;
    } else if (cmd.icon === 'text-color') {
      btn.innerHTML =
        `<span class="fmt-glyph">가<span class="fmt-colorbar" data-sw="text"></span></span>`;
    } else if (cmd.icon === 'highlight') {
      btn.innerHTML = `<span class="fmt-glyph fmt-mark">가</span>`;
    } else {
      btn.innerHTML = svg(cmd.icon);
    }
    const sw = btn.querySelector('[data-sw]') as HTMLElement | null;
    if (sw) this.valueSwatches.push({ cmd, sw });
    this.toggleBtns.push({ cmd, btn });
    btn.addEventListener('click', () => this.runTool(cmd));
    return btn;
  }

  private valueBox(cmd: AppCommand): { el: HTMLButtonElement } {
    const el = document.createElement('button');
    el.className = 'fmt-box';
    el.type = 'button';
    const label = t(cmd.label);
    el.title = label;
    el.setAttribute('aria-label', label);
    const text = document.createElement('span');
    text.className = 'fmt-box-text';
    if (cmd.id === 'line-spacing') {
      el.innerHTML = '';
      el.append(iconSpan('line-spacing'), text, iconSpan('chevron'));
    } else if (cmd.id === 'font-size') {
      el.classList.add('fmt-box-narrow');
      el.append(text, iconSpan('chevron'));
    } else if (cmd.id === 'font') {
      el.classList.add('fmt-box-wide');
      el.append(text, iconSpan('chevron'));
    } else {
      el.classList.add('fmt-box-mid');
      el.append(text, iconSpan('chevron'));
    }
    if (cmd.id === 'text-color' || cmd.id === 'highlight') {
      // 색 상자는 값 대신 현재 색 띠를 보여준다 — 글자는 라벨 그대로.
      text.textContent = '';
    }
    this.valueBoxes.push({ cmd, el, label: text });
    el.addEventListener('click', () => this.runTool(cmd));
    return { el };
  }

  private runTool(cmd: AppCommand): void {
    const editor = this.editor();
    if (!editor) return;
    if (cmd.id === 'app:save') {
      this.hooks.onSave();
      return;
    }
    if (cmd.id === 'app:print' || cmd.id === 'app:export-pdf') {
      this.hooks.onPrint(cmd.id === 'app:print' ? 'print' : 'pdf');
      return;
    }
    if (cmd.id === 'undo') {
      editor.focusStudio();
      editor.undo();
      this.scheduleRefresh();
      return;
    }
    if (cmd.id === 'redo') {
      editor.focusStudio();
      editor.redo();
      this.scheduleRefresh();
      return;
    }
    if (!cmd.studioId) return;
    editor.focusStudio();
    editor.runCommand(cmd.studioId, cmd.params, cmd.allowDialog ?? false);
    this.scheduleRefresh();
  }

  /** 실행 뒤 서식 표시를 새로 읽는다(토글·대화상자 적용 반영). */
  private scheduleRefresh(): void {
    if (this.refreshTimer !== null) clearTimeout(this.refreshTimer);
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = null;
      const editor = this.editor();
      const studio = editor?.studioInstance;
      if (!editor || !studio) return;
      void formatStateStudio(studio).then((s) => {
        if (this.editor() === editor) this.showFormat(s);
      });
      this.refresh();
      this.hooks.onRan();
    }, 300);
  }

  private showFormat(s: StudioFormatState): void {
    for (const { cmd, btn } of this.toggleBtns) {
      btn.classList.toggle('on', toggleOn(cmd, s));
    }
    for (const { cmd, el, label } of this.valueBoxes) {
      if (cmd.id === 'text-color' || cmd.id === 'highlight') continue;
      label.textContent = valueText(cmd, s);
      el.classList.toggle('empty', label.textContent === '' && cmd.id !== 'style');
    }
    // 색을 모르면 단추 모양(빨강 글자 띠·노랑 형광펜)으로 둔다.
    for (const { cmd, sw } of this.valueSwatches) {
      if (cmd.id === 'text-color') sw.style.background = s.textColor ?? '';
      // HWP는 음영 없음을 흰색으로 준다 — 형광펜이 없는 것으로 본다.
      else sw.style.background = s.highlightColor && !/^#fff{3}$/i.test(s.highlightColor) ? s.highlightColor : '';
    }
  }
}

function sep(): HTMLElement {
  const el = document.createElement('span');
  el.className = 'tb-sep';
  el.setAttribute('aria-hidden', 'true');
  return el;
}

function iconSpan(name: string): HTMLElement {
  const el = document.createElement('span');
  el.className = 'fmt-ico';
  el.innerHTML = svg(name);
  return el;
}
