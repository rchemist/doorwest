// 패널에서 일하는 동안에는 문서(studio iframe)가 스스로 포커스를 가져가지 못하게 한다 — 적던 요청이
// 문서에 들어가지 않는다. 문서는 사용자가 눌렀을 때 포커스를 받는다.

export class ComposerFocus {
  /** 입력 칸이 포커스의 주인인가. */
  private held = false;
  /** 눌림을 볼 수 있는 문서 창. 못 보는 창에서는 포커스를 되찾지 않는다(누른 것일 수 있다). */
  private watched = new WeakSet<Element>();

  constructor(
    private panel: HTMLElement,
    private input: HTMLTextAreaElement,
  ) {
    input.addEventListener('focus', () => (this.held = true));
    document.addEventListener(
      'pointerdown',
      (e) => {
        // 패널 밖(제목 표시줄·명령 영역·확인 창)을 누르면 놓는다.
        if (!panel.contains(e.target as Node)) this.held = false;
      },
      true,
    );
    // load는 올라오지 않으므로 잡는 단계에서 받는다. studio iframe은 나중에 생긴다.
    document.addEventListener(
      'load',
      (e) => {
        if (e.target instanceof HTMLIFrameElement) this.watch(e.target);
      },
      true,
    );
    // 포커스가 iframe으로 들어가면 바깥 창은 blur를 받는다.
    window.addEventListener('blur', () => this.reclaimSoon());
  }

  private watch(frame: HTMLIFrameElement): void {
    try {
      const inner = frame.contentWindow;
      if (!inner) return;
      for (const type of ['pointerdown', 'mousedown']) {
        inner.addEventListener(type, () => (this.held = false), true);
      }
      inner.addEventListener('focusin', () => this.reclaimSoon(), true);
      this.watched.add(frame);
    } catch {
      // 다른 출처의 창은 지켜보지 않는다.
    }
  }

  /** 보내기·카드 답·되돌리기 뒤. */
  take(): void {
    if (this.panel.hidden) return;
    this.held = true;
    window.focus();
    this.input.focus();
  }

  /** 메뉴 명령처럼 문서 쪽 일을 시작할 때. */
  release(): void {
    this.held = false;
  }

  private reclaimSoon(): void {
    setTimeout(() => {
      const active = document.activeElement;
      if (this.held && active && this.watched.has(active)) this.take();
    }, 0);
  }
}
