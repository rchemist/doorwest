// 입력 칸에 붙인 참고 파일. 보낼 때 Rust가 세션 폴더로 복사한다(src-tauri/src/agent/attach.rs).
import { agent, type PickedFile } from './ai-client';
import { button, el, iconLine } from './ai-cards';
import { t, tx } from './i18n';
import { svg } from './icons';

/** 에이전트가 직접 읽지 못하는 문서. 첨부 대신 탭으로 여는 길을 함께 준다. */
const OPENABLE = /\.hwpx?$/i;

export function fileChip(file: PickedFile): HTMLElement {
  return iconLine('paperclip', file.name, 'ai-chip');
}

export class Attachments {
  /** 보낼 첨부 목록과 안내. 입력 칸 위에 둔다. */
  readonly element = el('div', 'ai-attachments');
  readonly pickButton = el('button', 'dw-btn ai-attach');
  private chips = el('div', 'ai-chips');
  private warning = el('div', 'ai-detail ai-warning');
  private files: PickedFile[] = [];

  constructor(private openInTab: (path: string) => void) {
    this.pickButton.type = 'button';
    this.pickButton.innerHTML = svg('paperclip');
    this.pickButton.append(el('span', '', t('첨부')));
    this.pickButton.addEventListener('click', () => {
      void agent.pickAttachments().then((files) => this.add(files));
    });
    this.warning.hidden = true;
    this.element.append(this.chips, this.warning);
  }

  async drop(paths: string[]): Promise<void> {
    this.add(await agent.inspectAttachments(paths));
  }

  add(files: PickedFile[]): void {
    const refused: string[] = [];
    for (const file of files) {
      if (file.problem === 'too-large') refused.push(tx('{name}: 50 MB보다 커서 첨부하지 못합니다', { name: file.name }));
      else if (file.problem) refused.push(tx('{name}: 첨부하지 못합니다', { name: file.name }));
      else if (!this.files.some((other) => other.path === file.path)) this.files.push(file);
    }
    this.warn(refused.join('\n'));
    this.render();
  }

  warn(message: string): void {
    this.warning.textContent = message;
    this.warning.hidden = message === '';
  }

  /** 보낼 것을 꺼내 비운다. */
  take(): PickedFile[] {
    const files = this.files;
    this.files = [];
    this.warn('');
    this.render();
    return files;
  }

  private render(): void {
    this.chips.replaceChildren(
      ...this.files.map((file) => {
        const chip = fileChip(file);
        const drop = (): void => {
          this.files = this.files.filter((other) => other !== file);
          this.render();
        };
        if (OPENABLE.test(file.name)) {
          chip.append(
            button(t('탭으로 열기'), () => {
              drop();
              this.openInTab(file.path);
            }),
          );
        }
        chip.append(button(t('빼기'), drop));
        return chip;
      }),
    );
  }
}
