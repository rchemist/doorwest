// 문서 편집기 공용 계약. 탭·도구 막대·메뉴는 이 인터페이스만 본다(형식별 편집기는 감춘다).
import type { SaveIntent } from './save-protection';
import { t } from './i18n';

/** 앱 수준 명령: 찾기·확대·축소와 HWP 서식 단추 명령(도구 막대가 그대로 넘긴다). */
export type EditorCommand =
  | 'find'
  | 'zoom-in'
  | 'zoom-out'
  | 'zoom-actual'
  | 'zoom-fit'
  | 'bold'
  | 'italic'
  | 'underline'
  | 'align-left'
  | 'align-center'
  | 'align-right'
  | 'size-up'
  | 'size-down';

export interface DocEditor {
  /** 탭 내용이 그려지는 뿌리 요소. 탭 바뀔 때 숨기거나 보인다. */
  readonly container: HTMLElement;
  /** 문서 바이트와 이름으로 편집기를 차린다. 실패해도 던지지 않고 화면에 알린다. */
  load(bytes: Uint8Array, name: string): Promise<void>;
  /** 저장할 바이트. 지원하지 않는 편집기면 Error를 던진다. name은 다른 이름으로 저장할 자리. */
  /** 디스크에 쓸 바이트. 암호 문서면 암호본이다(intent가 묻는 방식을 정한다). */
  exportBytes(name?: string, intent?: SaveIntent): Promise<Uint8Array>;
  /** 메모리에만 둘 평문(AI 되돌리기 사본). 파일에 쓰지 않는다. */
  plainBytes?(): Promise<Uint8Array>;
  /** 암호로 보호한 문서다: 내용에서 나온 것(첫 쪽 그림)을 디스크에 남기지 않는다. */
  readonly sealed?: boolean;
  isDirty(): boolean;
  /** 바뀜 상태가 처음 true가 되거나 false로 돌아갈 때(저장·markSaved) 부른 콜백을 받는다. */
  onDirty(cb: () => void): void;
  /** 파일에 쓴 바이트(exportBytes가 준 것)를 넘긴다. */
  markSaved(saved: Uint8Array): void | Promise<void>;
  undo(): void;
  redo(): void;
  /** 앱 수준 명령(find·zoom-*)을 편집기 동작으로 옮긴다. */
  exec(command: EditorCommand, params?: Record<string, unknown>): void;
  /**
   * 편집기 안에서 호스트가 대신 받기로 한 단축키(Cmd+S 등)가 눌렸을 때 커맨드 아이디를
   * 받는다. 지원하지 않는 편집기는 놓아둔다(호스트 단축키 opt-in은 HWP 편집기만).
   */
  onHostShortcut?(cb: (commandId: string) => void): void;
  focus(): void;
  destroy(): void;

  /** 사본을 같은 탭에 다시 싣는다. 저장하기 전까지 바뀐 문서다. */
  restore?(bytes: Uint8Array, name: string): Promise<void>;

  // ── 임시 보관(draft-schedule.ts). 내용을 고치지 않는 편집기는 두지 않는다. ──
  /** 편집마다 달라지는 번호. */
  draftSeq?(): string;
  /** 지금은 뜨지 않는다(한글 조합·끌기 중). */
  draftBusy?(): boolean;
  /** 뜨면 입력 중인 것이 확정돼 버린다. 끝날 때까지 뜨지 않는다. */
  draftEditing?(): boolean;
  /** 화면·저장 표시를 건드리지 않고 뜬 지금 내용. 보관하면 안 되는 문서(암호)면 null. */
  draftBytes?(): Promise<Uint8Array | null>;
  /** 되살린 내용이다: 저장할 때까지 바뀜으로 둔다. */
  holdDirty?(): void;
  /** 문서를 싣지 못했다(load는 던지지 않고 화면에 알리기도 한다). */
  readonly loadFailed?: boolean;
}

/** HWP·Office가 아닌 형식의 자리 표시 보기. 지금은 문서 이름과 안내만 보인다. */
export class UnsupportedViewer implements DocEditor {
  readonly container: HTMLElement;
  private dirtyCb: (() => void) | null = null;

  constructor(kind: string, name: string) {
    this.container = document.createElement('div');
    this.container.className = 'viewer-empty';
    const icon = document.createElement('div');
    icon.className = 'viewer-icon';
    icon.innerHTML = `<svg viewBox="0 0 16 16" width="40" height="40" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round"><path d="M4 2.5h5.2L12.5 6v7.5H4Z"/><path d="M9 2.5V6h3.5"/></svg>`;
    const title = document.createElement('div');
    title.className = 'viewer-name';
    title.textContent = name;
    const kindLine = document.createElement('div');
    kindLine.className = 'viewer-kind';
    kindLine.textContent = kind;
    const msg = document.createElement('div');
    msg.className = 'viewer-msg';
    msg.textContent = t('이 형식은 곧 지원할 예정입니다');
    this.container.append(icon, title, kindLine, msg);
  }

  async load(): Promise<void> {}
  async exportBytes(): Promise<Uint8Array> {
    throw new Error('unsupported');
  }
  isDirty(): boolean {
    return false;
  }
  onDirty(cb: () => void): void {
    this.dirtyCb = cb;
  }
  markSaved(): void {
    this.dirtyCb?.();
  }
  undo(): void {}
  redo(): void {}
  exec(): void {}
  focus(): void {
    this.container.focus();
  }
  destroy(): void {
    this.container.remove();
  }
}
