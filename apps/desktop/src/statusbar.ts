// 아래쪽 상태 막대(모든 형식 공용, 목업 Main.dc.html): `1 / 2쪽 · 1단` +
// 위험 칩 자리(W1R까지 숨김) + 스프링 + `쪽 맞춤` + 줌 슬라이더 + `100 %`.
// 줄·칸·삽입/겹쳐쓰기는 SDK가 주지 않아 두지 않는다(보고서에 적는다).
// 줌 슬라이더는 studio view:zoom-in/out(0.1 단위)을 목표치까지 보내고,
// % 글자를 누르면 studio 확대 대화상자를 연다.
import type { HwpEditor } from './hwp-editor';
import { contextStudio } from './hwp-sdk';
import { t, tx } from './i18n';
import { isWindows } from './platform';
import { OfficeEditor } from './office-editor';
import { PdfEditor } from './pdf/pdf-editor';
import type { Tab } from './tabs';

export class Statusbar {
  readonly element: HTMLElement;
  private pageEl: HTMLElement;
  private sectionEl: HTMLElement;
  private riskEl: HTMLElement;
  private fitBtn: HTMLButtonElement;
  private slider: HTMLInputElement;
  private pctBtn: HTMLButtonElement;
  private tab: Tab | null = null;

  constructor() {
    this.element = document.createElement('footer');
    this.element.id = 'statusbar';
    this.pageEl = document.createElement('span');
    this.sectionEl = document.createElement('span');
    this.riskEl = document.createElement('span');
    this.riskEl.className = 'chip chip-risk';
    this.riskEl.hidden = true; // W1R 위험도까지 숨김
    this.fitBtn = document.createElement('button');
    this.fitBtn.className = 'status-link';
    this.fitBtn.type = 'button';
    this.fitBtn.textContent = t('쪽 맞춤');
    this.fitBtn.title = t('쪽 맞춤');
    this.fitBtn.addEventListener('click', () => this.tab?.editor.exec('zoom-fit'));
    this.slider = document.createElement('input');
    this.slider.className = 'zoom-slider';
    this.slider.type = 'range';
    this.slider.min = '50';
    this.slider.max = '200';
    this.slider.step = '10';
    this.slider.value = '100';
    this.slider.setAttribute('aria-label', t('확대'));
    this.slider.addEventListener('change', () => void this.applySlider());
    this.pctBtn = document.createElement('button');
    this.pctBtn.className = 'status-link';
    this.pctBtn.type = 'button';
    this.pctBtn.title = t('실제 크기');
    this.pctBtn.addEventListener('click', () => {
      const office = this.office();
      if (office) office.setZoom(1);
      else this.editor()?.runCommand('view:zoom-dialog', undefined, true);
    });
    const spring = document.createElement('span');
    spring.className = 'tb-spring';
    // 홈(열린 문서가 없을 때)에서만 보이는 안내.
    const note = document.createElement('span');
    note.className = 'home-note';
    note.innerHTML = '<i></i>';
    note.append(t(isWindows ? '모든 문서는 이 컴퓨터 안에서만 열립니다' : '모든 문서는 이 Mac 안에서만 열립니다'));
    const formats = document.createElement('span');
    formats.className = 'home-formats';
    formats.textContent = 'HWP, HWPX, DOCX, XLSX, PPTX, PDF';
    this.element.append(note, this.pageEl, this.sectionEl, this.riskEl, spring, this.fitBtn, this.slider, this.pctBtn, formats);
    this.setTab(null);
  }

  setTab(tab: Tab | null): void {
    this.tab = tab;
    this.element.classList.toggle('is-home', tab === null);
    void this.refresh();
  }

  /** 내용·선택·줌이 바뀌면 다시 읽는다. */
  async refresh(): Promise<void> {
    const office = this.office();
    if (office) {
      this.pageEl.textContent = office.statusText();
      this.sectionEl.textContent = '';
      this.showZoom(office.zoomLevel);
      return;
    }
    const editor = this.editor();
    if (!editor) {
      this.pageEl.textContent = '';
      this.sectionEl.textContent = '';
      this.pctBtn.textContent = '';
      return;
    }
    try {
      const shell = await editor.readShellState();
      const total = shell.pageCount ?? 0;
      const cur = editor.visiblePage ?? shell.page ?? 0;
      this.pageEl.textContent = total > 0 ? tx('{c} / {t}쪽', { c: cur, t: total }) : '';
      this.sectionEl.textContent =
        shell.section !== null && shell.section !== undefined ? tx('{n}단', { n: shell.section + 1 }) : '';
    } catch {
      // 읽기에 실패하면 막대를 비워 둔다.
    }
    const studio = editor.studioInstance;
    if (studio) {
      const ctx = await contextStudio(studio);
      if (ctx) this.showZoom(ctx.zoom);
    }
  }

  private editor(): HwpEditor | null {
    const editor = this.tab?.editor as HwpEditor | undefined;
    return editor && typeof editor.runCommand === 'function' ? editor : null;
  }

  /** 쪽 글자·배율을 스스로 아는 편집기(Office·PDF). */
  private office(): OfficeEditor | PdfEditor | null {
    const editor = this.tab?.editor;
    return editor instanceof OfficeEditor || editor instanceof PdfEditor ? editor : null;
  }

  private showZoom(zoom: number): void {
    const pct = Math.round(zoom * 100);
    this.slider.value = String(Math.min(200, Math.max(50, pct)));
    this.pctBtn.textContent = tx('{n} %', { n: pct });
  }

  /** 슬라이더 목표치까지 0.1 단위 확대/축소를 보낸다. */
  private async applySlider(): Promise<void> {
    const office = this.office();
    if (office) {
      office.setZoom(Number(this.slider.value) / 100);
      return;
    }
    const editor = this.editor();
    if (!editor) return;
    const target = Number(this.slider.value) / 100;
    let guard = 20;
    while (guard-- > 0) {
      const studio = editor.studioInstance;
      const ctx = studio ? await contextStudio(studio) : null;
      if (!ctx) break;
      const diff = target - ctx.zoom;
      if (Math.abs(diff) < 0.05) {
        this.showZoom(ctx.zoom);
        break;
      }
      editor.runCommand(diff > 0 ? 'view:zoom-in' : 'view:zoom-out');
      await new Promise((r) => setTimeout(r, 60));
    }
    void this.refresh();
  }
}
