// Office 명령 영역: HWP와 같은 모양(도구 상자 + 서식 막대). 단추의 켜짐·값은 엔진의 명령 상태를
// 따른다(OfficeEditor.states). 문서 형식에 없는 명령은 만들지 않는다.
import type { CommandArea, HwpCommandAreaHooks } from './command-area';
import { HWP_FORMAT_TOGGLES, type AppCommand } from './commands';
import { t } from './i18n';
import { svg } from './icons';
import { officeValues } from './office';
import type { OfficeEditor } from './office-editor';
import { parseFonts } from './office-input';
import type { Tab } from './tabs';

const SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 44, 54, 72];

/** 서식 토글 → 켜짐을 알리는 명령(시트의 맞춤은 이름이 다르다). */
const STATE: Record<string, string[]> = {
  bold: ['.uno:Bold'],
  italic: ['.uno:Italic'],
  underline: ['.uno:Underline'],
  strike: ['.uno:Strikeout'],
  'align-left': ['.uno:LeftPara', '.uno:AlignLeft'],
  'align-center': ['.uno:CenterPara', '.uno:AlignHorizontalCenter'],
  'align-right': ['.uno:RightPara', '.uno:AlignRight'],
  'align-justify': ['.uno:JustifyPara', '.uno:AlignBlock'],
  bullet: ['.uno:DefaultBullet'],
  numbering: ['.uno:DefaultNumbering'],
};

/** 시트에는 없는 서식. */
const NOT_IN_SHEET = new Set(['bullet', 'numbering', 'indent-in', 'indent-out']);

const GLYPHS: Record<string, string> = {
  bold: 'font-weight:700',
  italic: 'font-style:italic',
  underline: 'text-decoration:underline',
  strike: 'text-decoration:line-through',
};

export class OfficeCommandArea implements CommandArea {
  readonly element: HTMLElement;
  private toolboxEl: HTMLElement;
  private formatEl: HTMLElement;
  private editor: OfficeEditor | null = null;
  private fontSelect: HTMLSelectElement | null = null;
  private sizeSelect: HTMLSelectElement | null = null;
  private toggles: Array<{ id: string; btn: HTMLButtonElement }> = [];
  private undoBtn: HTMLButtonElement | null = null;
  private redoBtn: HTMLButtonElement | null = null;
  private tablePanel: HTMLElement | null = null;

  constructor(private readonly hooks: HwpCommandAreaHooks) {
    this.element = document.createElement('div');
    this.element.className = 'cmd-area office-cmd';
    this.element.hidden = true;
    this.toolboxEl = document.createElement('div');
    this.toolboxEl.className = 'toolbox';
    this.formatEl = document.createElement('div');
    this.formatEl.className = 'formatbar';
    this.element.append(this.toolboxEl, this.formatEl);
    // 막대를 눌러도 문서의 입력 자리가 유지되게 한다(값 상자는 제 일을 해야 하므로 뺀다).
    this.element.addEventListener('mousedown', (e) => {
      if (!(e.target as HTMLElement).closest('select, input')) e.preventDefault();
    });
  }

  setTab(tab: Tab | null): void {
    const editor = tab?.editor as OfficeEditor | undefined;
    const office = typeof editor?.insertTable === 'function' && editor.docType !== null ? editor : null;
    if (office && office === this.editor) return this.refresh();
    this.editor = office;
    this.element.hidden = !office;
    this.toolboxEl.replaceChildren();
    this.formatEl.replaceChildren();
    this.toggles = [];
    this.fontSelect = null;
    this.sizeSelect = null;
    this.tablePanel = null;
    if (!office) return;
    office.onStateChanged(() => {
      if (this.editor === office) this.refresh();
    });
    this.build(office);
    this.refresh();
  }

  destroy(): void {
    this.element.remove();
  }

  private build(editor: OfficeEditor): void {
    const sheet = editor.docType === 'sheet';
    const tool = (label: string, icon: string, run: () => void) => {
      const btn = document.createElement('button');
      btn.className = 'tb-big';
      btn.type = 'button';
      btn.title = t(label);
      btn.setAttribute('aria-label', t(label));
      btn.innerHTML = `${svg(icon)}<span>${t(label)}</span>`;
      btn.addEventListener('click', run);
      this.toolboxEl.append(btn);
      return btn;
    };
    tool('저장', 'tb-save', () => this.hooks.onSave());
    tool('인쇄', 'tb-print', () => this.hooks.onPrint('print'));
    tool('PDF', 'tb-pdf', () => this.hooks.onPrint('pdf'));
    this.toolboxEl.append(sep());
    tool('오려 두기', 'tb-cut', () => void editor.clipboard('cut'));
    tool('복사', 'tb-copy', () => void editor.clipboard('copy'));
    tool('붙이기', 'tb-paste', () => void editor.clipboard('paste'));
    this.toolboxEl.append(sep());
    if (!sheet) tool('표', 'tb-table', () => this.toggleTablePanel(editor));
    tool('찾기', 'tb-find', () => void editor.run('find'));
    const spring = document.createElement('span');
    spring.className = 'tb-spring';
    this.toolboxEl.append(spring);
    this.undoBtn = tool('되돌리기', 'undo', () => editor.undo());
    this.redoBtn = tool('다시 실행', 'redo', () => editor.redo());

    this.fontSelect = select(t('글꼴'), 'office-font', (value) => editor.setFont(value));
    this.sizeSelect = select(t('글자 크기'), 'office-size', (value) => editor.setFontSize(Number(value)));
    for (const size of SIZES) this.sizeSelect.add(new Option(String(size), String(size)));
    this.formatEl.append(this.fontSelect, this.sizeSelect, sep());
    void this.loadFonts(editor);
    const groups = [HWP_FORMAT_TOGGLES.slice(0, 4), HWP_FORMAT_TOGGLES.slice(4, 8), HWP_FORMAT_TOGGLES.slice(8)];
    for (const group of groups) {
      const commands = group.filter((cmd) => !(sheet && NOT_IN_SHEET.has(cmd.id)));
      if (commands.length === 0) continue;
      for (const cmd of commands) this.formatEl.append(this.toggle(editor, cmd));
      this.formatEl.append(sep());
    }
  }

  private toggle(editor: OfficeEditor, cmd: AppCommand): HTMLButtonElement {
    const btn = document.createElement('button');
    btn.className = 'fmt-btn';
    btn.type = 'button';
    btn.title = t(cmd.label);
    btn.setAttribute('aria-label', t(cmd.label));
    // HWP 서식 막대와 같은 글자 모양 단추를 쓴다.
    if (GLYPHS[cmd.id]) {
      const glyph = document.createElement('span');
      glyph.className = 'fmt-glyph';
      glyph.style.cssText = GLYPHS[cmd.id];
      glyph.textContent = t('가');
      btn.append(glyph);
    } else {
      btn.innerHTML = svg(cmd.icon);
    }
    btn.addEventListener('click', () => void editor.run(cmd.id));
    this.toggles.push({ id: cmd.id, btn });
    return btn;
  }

  private async loadFonts(editor: OfficeEditor): Promise<void> {
    const key = editor.docKey;
    if (key === null) return;
    const fonts = parseFonts(await officeValues(key, '.uno:CharFontName').catch(() => ''));
    if (this.editor !== editor || !this.fontSelect) return;
    for (const name of fonts) this.fontSelect.add(new Option(name, name));
    this.refresh();
  }

  refresh(): void {
    const states = this.editor?.states;
    if (!states) return;
    for (const { id, btn } of this.toggles) {
      btn.classList.toggle('on', STATE[id]?.some((command) => states.get(command) === 'true') ?? false);
    }
    show(this.fontSelect, states.get('.uno:CharFontName') ?? '');
    show(this.sizeSelect, states.get('.uno:FontHeight') ?? '');
    if (this.undoBtn) this.undoBtn.disabled = states.get('.uno:Undo') === 'disabled';
    if (this.redoBtn) this.redoBtn.disabled = states.get('.uno:Redo') === 'disabled';
  }

  /** 표 넣기: 행·열을 적는 작은 판. */
  private toggleTablePanel(editor: OfficeEditor): void {
    if (this.tablePanel) {
      this.tablePanel.remove();
      this.tablePanel = null;
      return;
    }
    const panel = document.createElement('form');
    panel.className = 'office-table-panel';
    const field = (label: string, value: number) => {
      const wrap = document.createElement('label');
      const input = document.createElement('input');
      input.type = 'number';
      input.min = '1';
      input.max = '50';
      input.value = String(value);
      wrap.append(t(label), input);
      panel.append(wrap);
      return input;
    };
    const rows = field('행', 3);
    const columns = field('열', 3);
    const ok = document.createElement('button');
    ok.type = 'submit';
    ok.className = 'tb-btn';
    ok.textContent = t('넣기');
    panel.append(ok);
    const count = (input: HTMLInputElement) => Math.min(50, Math.max(1, Math.round(Number(input.value)) || 1));
    panel.addEventListener('submit', (e) => {
      e.preventDefault();
      this.toggleTablePanel(editor);
      editor.insertTable(count(rows), count(columns));
    });
    panel.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        this.toggleTablePanel(editor);
        editor.focus();
      }
    });
    this.tablePanel = panel;
    this.element.append(panel);
    rows.focus();
  }

  /** 메뉴의 "표". */
  openTablePanel(): void {
    if (this.editor && this.editor.docType !== 'sheet' && !this.tablePanel) this.toggleTablePanel(this.editor);
  }
}

function select(label: string, className: string, change: (value: string) => void): HTMLSelectElement {
  const el = document.createElement('select');
  el.className = `fmt-box ${className}`;
  el.title = label;
  el.setAttribute('aria-label', label);
  el.add(new Option('', ''));
  el.addEventListener('change', () => {
    if (el.value) change(el.value);
  });
  return el;
}

/** 목록에 없는 값도 그대로 보여 준다. */
function show(el: HTMLSelectElement | null, value: string): void {
  if (!el) return;
  if (value && ![...el.options].some((o) => o.value === value)) el.add(new Option(value, value));
  el.value = value;
}

function sep(): HTMLElement {
  const el = document.createElement('span');
  el.className = 'tb-sep';
  el.setAttribute('aria-hidden', 'true');
  return el;
}
