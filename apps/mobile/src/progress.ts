import { t } from './i18n';

// 진행 표시: 눈에 띄게 걸리는 모든 동작(저장·보내기 준비·인쇄 준비·서명 넣기 등)에 쓰는 하나의 카드.
// 모양은 문서 여는 카드(.load-card·.lc-*)와 같다. 화면을 덮어 두 번 누르기를 막고, 그만둘 수 있는
// 동작이면 "그만두기" 단추를 단다.
//
// - 짧은 동작이 깜빡이지 않게 카드는 SHOW_DELAY 뒤에 나타난다. 지연은 CSS animation-delay라서
//   그 사이에 메인 스레드가 붙잡혀도(WASM 내보내기 등 동기 작업) 제때 나타난다.
// - 쪽수를 모르면 막대가 좌우로 흐르는 "모름" 모드다. transform 애니메이션이라 합성 단계에서 돌아
//   메인 스레드가 붙잡혀 있어도 멈추지 않는다(여는 카드의 막대와 같은 원리).
// - 동기 작업 앞에서는 반드시 `await p.ready`(withProgress가 대신 해 준다): 카드가 화면에 한 번
//   올라가야 붙잡힌 동안에도 애니메이션이 돈다.

export type ProgressOptions = {
  /** 카드의 큰 글: "저장하는 중" 등 */
  title: string;
  /** 왼쪽 위 작은 표: HWP·PDF 등. 없으면 숨긴다. */
  kind?: string;
  /** 전체 개수. 주면 N/M 막대, 없으면 흐르는 막대. */
  total?: number;
  /** 개수 뒤에 붙는 말(기본 "쪽") */
  unit?: string;
  /** 주면 "그만두기" 단추를 단다. 누르면 한 번만 부른다. */
  onCancel?: () => void;
  /** 나타나기까지 기다리는 시간(ms). 기본 300. */
  delay?: number;
};

export type Progress = {
  /** 카드가 화면에 한 번 그려졌을 때 풀린다. 동기 작업은 이 뒤에 시작한다. */
  ready: Promise<void>;
  /** 진행을 고친다. total을 주면 전체 개수도 바꾼다(모름 → N/M으로 바뀐다). */
  set(done: number, total?: number): void;
  /** 큰 글을 바꾼다. */
  title(text: string): void;
  /** 카드를 거둔다. 여러 번 불러도 된다. */
  done(): void;
};

const SHOW_DELAY = 300;

/** 화면이 한 번 그려질 때까지 기다린다(두 프레임 뒤). */
export const nextPaint = () =>
  new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 0))));

export function startProgress(o: ProgressOptions): Progress {
  const unit = o.unit ?? t("쪽");
  let total = o.total ?? 0;
  const wrap = document.createElement('div');
  wrap.className = 'dw-progress';
  wrap.style.setProperty('--dw-delay', `${o.delay ?? SHOW_DELAY}ms`);
  wrap.innerHTML = `<div class="load-card" role="status" aria-live="polite">
      <div class="lc-head"><span class="lc-kind"></span><span class="lc-size"></span></div>
      <p class="lc-line"></p>
      <div class="lc-bar"><span></span></div>
    </div>`;
  const kindEl = wrap.querySelector<HTMLElement>('.lc-kind')!;
  const countEl = wrap.querySelector<HTMLElement>('.lc-size')!;
  const lineEl = wrap.querySelector<HTMLElement>('.lc-line')!;
  const barEl = wrap.querySelector<HTMLElement>('.lc-bar span')!;
  kindEl.textContent = o.kind ?? '';
  kindEl.hidden = !o.kind;
  lineEl.textContent = o.title;
  if (o.onCancel) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'pp-cancel';
    btn.textContent = t("그만두기");
    const cancel = o.onCancel;
    btn.addEventListener('click', () => { btn.disabled = true; cancel(); }, { once: true });
    wrap.querySelector('.load-card')!.appendChild(btn);
  }
  const set = (done: number, t?: number) => {
    if (t !== undefined) total = t;
    if (total > 0) {
      barEl.classList.remove('indet');
      countEl.textContent = `${Math.min(done, total)}/${total}${unit}`;
      barEl.style.transform = `scaleX(${Math.min(1, done / total)})`;
    } else {
      barEl.classList.add('indet');
      countEl.textContent = '';
    }
  };
  set(0);
  document.body.appendChild(wrap);
  return {
    ready: nextPaint(),
    set,
    title: (text) => { lineEl.textContent = text; },
    done: () => wrap.remove(),
  };
}

/** 진행 카드를 띄우고 카드가 그려진 뒤 fn을 돌린다. 끝나면(실패해도) 카드를 거둔다. */
export async function withProgress<T>(o: ProgressOptions, fn: (p: Progress) => Promise<T> | T): Promise<T> {
  const p = startProgress(o);
  try {
    await p.ready;
    return await fn(p);
  } finally {
    p.done();
  }
}
