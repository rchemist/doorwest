// PDF 탭의 명령 막대: 저장·인쇄, 채우기·서명 도구, 번호 가리기, 되돌리기·찾기.
import { drawMark } from '../../../mobile/src/mark';
import type { CommandArea, HwpCommandAreaHooks } from '../command-area';
import { t } from '../i18n';
import { svg } from '../icons';
import type { Tab } from '../tabs';
import { PdfEditor, type PdfTool } from './pdf-editor';
import { openFillDialog, openPeopleDialog } from './pdf-myinfo';
import { pickSignature } from './pdf-sign-dialog';
import { maskNumbers } from './pdf-mask';

const icon = (body: string): string =>
  `<svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;

const ICONS = {
  select: icon('<path d="M5 3l10 7-5 .7L13 16l-2 1-2.6-5.2L5 15Z"/>'),
  text: icon('<path d="M4 5V4h12v1"/><path d="M10 4v12"/><path d="M8 16h4"/>'),
  sign: icon('<path d="M3 14c3-7 5-9 6-8s-2 8 0 8 3-4 4-3 0 3 1 3 2-1 3-2"/><path d="M3 17h14"/>'),
  check: icon('<path d="M4 10.5l4 4L16 6"/>'),
  circle: icon('<circle cx="10" cy="10" r="6.5"/>'),
  cross: icon('<path d="M5 5l10 10M15 5 5 15"/>'),
  date: icon('<rect x="3" y="4.5" width="14" height="12" rx="2"/><path d="M3 8.5h14M7 3v3M13 3v3"/>'),
  redact: icon('<rect x="3" y="7" width="14" height="6" rx="1" fill="currentColor"/>'),
  fill: icon('<rect x="3" y="4" width="14" height="12" rx="2"/><path d="M6 8h8M6 12h5"/>'),
  person: icon('<circle cx="10" cy="7" r="3"/><path d="M4.5 16.5c.8-3 3-4.5 5.5-4.5s4.7 1.5 5.5 4.5"/>'),
  mask: icon('<path d="M10 3l6 2.5V10c0 3.5-2.5 6-6 7-3.5-1-6-3.5-6-7V5.5Z"/><path d="M7 10h6"/>'),
};

type Mark = 'check' | 'circle' | 'cross';

export class PdfCommandArea implements CommandArea {
  readonly element = document.createElement('div');
  private readonly toolbox = document.createElement('div');
  private editor: PdfEditor | null = null;
  private tab: Tab | null = null;
  private off: (() => void) | null = null;
  private tools: { tool: PdfTool; mark?: Mark; btn: HTMLButtonElement }[] = [];
  private undoBtn: HTMLButtonElement;
  private redoBtn: HTMLButtonElement;
  private fillBtn: HTMLButtonElement;
  private mark: Mark = 'check';

  constructor(hooks: HwpCommandAreaHooks) {
    this.element.className = 'cmd-area pdf-cmd';
    this.element.hidden = true;
    this.toolbox.className = 'toolbox';
    this.element.append(this.toolbox);
    // 막대를 눌러도 적던 칸의 초점이 먼저 사라지지 않게(단추가 스스로 넣는다).
    this.element.addEventListener('mousedown', (e) => e.preventDefault());

    const add = (label: string, glyph: string, run: () => void): HTMLButtonElement => {
      const btn = document.createElement('button');
      btn.className = 'tb-big';
      btn.type = 'button';
      btn.title = label;
      btn.setAttribute('aria-label', label);
      btn.innerHTML = `${glyph}<span>${label}</span>`;
      btn.addEventListener('click', run);
      this.toolbox.append(btn);
      return btn;
    };
    const gap = (): void => {
      const s = document.createElement('span');
      s.className = 'tb-sep';
      this.toolbox.append(s);
    };
    const tool = (label: string, glyph: string, value: PdfTool, mark?: Mark): void => {
      const btn = add(label, glyph, () => {
        const editor = this.editor;
        if (!editor) return;
        const active = editor.activeTool === value && (!mark || this.mark === mark);
        if (mark) this.mark = mark;
        editor.setTool(active ? 'select' : value, !active && mark ? drawMark(mark) : null);
      });
      this.tools.push({ tool: value, mark, btn });
    };

    add(t('저장'), svg('tb-save'), () => hooks.onSave());
    add(t('인쇄'), svg('tb-print'), () => hooks.onPrint('print'));
    gap();
    tool(t('선택'), ICONS.select, 'select');
    tool(t('글자 넣기'), ICONS.text, 'text');
    add(t('서명'), ICONS.sign, () => void this.sign());
    tool(t('체크'), ICONS.check, 'mark', 'check');
    tool(t('동그라미'), ICONS.circle, 'mark', 'circle');
    tool(t('가위표'), ICONS.cross, 'mark', 'cross');
    tool(t('날짜'), ICONS.date, 'date');
    tool(t('가리기'), ICONS.redact, 'redact');
    gap();
    this.fillBtn = add(t('내 정보로 채우기'), ICONS.fill, () => void this.fill());
    add(t('내 정보'), ICONS.person, () => openPeopleDialog());
    add(t('번호 가리기'), ICONS.mask, () => {
      if (this.editor && this.tab) void maskNumbers(this.editor, this.tab.record);
    });
    const spring = document.createElement('span');
    spring.className = 'tb-spring';
    this.toolbox.append(spring);
    this.undoBtn = add(t('되돌리기'), svg('undo'), () => this.editor?.undo());
    this.redoBtn = add(t('다시 실행'), svg('redo'), () => this.editor?.redo());
    add(t('찾기'), svg('tb-find'), () => this.editor?.exec('find'));
  }

  private async sign(): Promise<void> {
    const editor = this.editor;
    if (!editor) return;
    editor.setTool('select');
    const sign = await pickSignature();
    if (sign && this.editor === editor) {
      editor.setTool('sign', sign);
      editor.focus();
    }
  }

  private async fill(): Promise<void> {
    const editor = this.editor;
    if (!editor) return;
    const slots = await editor.fillSlots();
    openFillDialog(slots, (values) => editor.fill(values));
  }

  setTab(tab: Tab | null): void {
    this.tab = tab;
    const editor = tab?.editor instanceof PdfEditor ? tab.editor : null;
    if (editor !== this.editor) {
      this.off?.();
      this.editor = editor;
      this.off = editor?.onState(() => this.refresh()) ?? null;
    }
    this.element.hidden = !editor;
    this.refresh();
  }

  refresh(): void {
    const editor = this.editor;
    if (!editor) return;
    for (const { tool, mark, btn } of this.tools) {
      const on = editor.activeTool === tool && (!mark || mark === this.mark);
      btn.classList.toggle('on', on);
      btn.setAttribute('aria-pressed', String(on));
    }
    this.undoBtn.disabled = !editor.canUndo;
    this.redoBtn.disabled = !editor.canRedo;
    this.fillBtn.disabled = !editor.hasFields;
  }

  destroy(): void {
    this.off?.();
    this.element.remove();
  }
}
