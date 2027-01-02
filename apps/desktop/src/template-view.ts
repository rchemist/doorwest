// 템플릿 화면: 홈의 한 줄, 모두 보기, 고른 뒤 AI에게 맡기기(.dev/시안/home 5·6·7).
import { agent as agentApi, type PickedFile } from './ai-client';
import { fileChip } from './ai-attach';
import { notice } from './dialog';
import { formatOf } from './home-model';
import { currentLang, t, tx } from './i18n';
import { svg } from './icons';
import { catalog, findTemplates, picture, requestText, type Catalog, type Template } from './templates';

export interface TemplateHooks {
  /** 새 문서로 연다. `request`가 있으면 AI에게 보낸다. */
  start(template: Template, format: Template['formats'][number], request: string | null, files: PickedFile[]): Promise<void>;
  /** "내 템플릿": 가지고 있는 파일을 골라 사본으로 연다. */
  useOwn(): void;
  agentName(): string;
  /** 홈으로 돌아간다. */
  close(): void;
}

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text?: string): HTMLElementTagNameMap[K] => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
};

const btn = (label: string, cls: string, onClick: () => void): HTMLButtonElement => {
  const b = el('button', cls, label);
  b.type = 'button';
  b.addEventListener('click', onClick);
  return b;
};

function image(file: Template['previews'][number], alt: string): HTMLImageElement {
  const img = el('img');
  img.alt = alt;
  void picture(file).then((url) => (img.src = url)).catch(() => {});
  return img;
}

const formatLabel = (one: Template): HTMLElement =>
  el('span', `fmt f-${formatOf(one.formats[0]) ?? 'none'}`, one.formats.map((f) => f.toUpperCase()).join(', '));

function card(one: Template, pick: (one: Template) => void): HTMLButtonElement {
  const b = el('button', 'tc');
  b.type = 'button';
  const well = el('span', `tw ${one.formats.includes('pptx') ? 'land' : 'port'}`);
  well.append(image(one.previews[0], ''));
  const meta = el('span', 'mt');
  meta.append(formatLabel(one), el('span', '', one.note));
  b.append(well, el('span', 'nm', `${one.title} · ${one.theme}`), meta);
  b.addEventListener('click', () => pick(one));
  return b;
}

/** 홈에 보이는 여섯: 종류가 고루 섞이게 종류마다 번갈아 고른다. */
function mixed(list: Catalog, count: number): Template[] {
  const groups = list.kinds.map((kind) => list.templates.filter((one) => one.kind === kind.id)).filter((g) => g.length);
  const out: Template[] = [];
  for (let i = 0; out.length < Math.min(count, list.templates.length); i++) {
    for (const group of groups) if (group[i] && out.length < count) out.push(group[i]);
  }
  return out;
}

/** 홈의 "템플릿으로 시작" 줄. 목록을 못 받으면 아무것도 보이지 않는다. */
export function templateStrip(open: (one: Template | null) => void): HTMLElement {
  const root = el('section', 'tpl');
  root.hidden = true;
  // 템플릿은 한국어 문서다.
  if (currentLang() !== 'ko') return root;
  void catalog().then((list) => {
    if (!list) return;
    const head = el('div', 'r-head');
    head.append(
      el('h3', '', t('템플릿으로 시작')),
      el('span', 'hint', t('고르고 몇 가지만 적으면 AI가 채워 줍니다')),
      btn(t('템플릿 모두 보기'), 'more', () => open(null)),
    );
    const row = el('div', 'tpl-row');
    row.append(...mixed(list, 6).map((one) => card(one, open)));
    root.append(head, row);
    root.hidden = false;
  });
  return root;
}

export class TemplateView {
  readonly element = el('main', 'home-main tpl-view');
  private kind = '';
  private query = '';
  private files: PickedFile[] = [];
  private answers: string[] = [];

  constructor(
    private readonly list: Catalog,
    private readonly hooks: TemplateHooks,
  ) {}

  /** 모두 보기. */
  gallery(): void {
    const back = btn(t('홈으로'), 'tpl-back', () => this.hooks.close());
    back.prepend(this.arrow());
    const head = el('div', 'g-head');
    const title = el('div');
    title.append(el('h1', '', t('템플릿')), el('p', '', t('마음에 드는 모양을 고르세요. 내용은 AI가 채우고, 나중에 모두 고칠 수 있습니다.')));
    const search = el('label', 'g-search');
    search.innerHTML = svg('find');
    const input = el('input');
    input.type = 'search';
    input.value = this.query;
    input.placeholder = t('템플릿 찾기');
    input.setAttribute('aria-label', t('템플릿 찾기'));
    input.addEventListener('input', () => {
      this.query = input.value;
      draw();
    });
    search.append(input);
    head.append(title, search);

    const grid = el('div', 'g-grid');
    const seg = el('div', 'seg');
    const used = new Set(this.list.templates.map((one) => one.kind));
    const kinds = [{ id: '', label: t('전체') }, ...this.list.kinds.filter((k) => used.has(k.id))];
    for (const kind of kinds) {
      const b = btn(kind.label, kind.id === this.kind ? 'on' : '', () => {
        this.kind = kind.id;
        for (const other of seg.children) other.classList.toggle('on', other === b);
        draw();
      });
      seg.append(b);
    }
    const own = btn(t('내 템플릿'), '', () => this.hooks.useOwn());
    own.title = t('가지고 있는 문서의 모양을 그대로 쓰고 내용만 새로 씁니다');
    seg.append(own);
    const draw = (): void => {
      const found = findTemplates(this.list.templates, this.kind, this.query);
      grid.replaceChildren(
        ...(found.length ? found.map((one) => card(one, (o) => this.detail(o))) : [el('p', 'none-found', t('맞는 템플릿이 없습니다'))]),
      );
    };
    draw();
    this.element.replaceChildren(back, head, seg, grid);
  }

  /** 고른 템플릿: 미리 보기, 다른 모양, 몇 가지 질문. */
  detail(one: Template): void {
    const back = btn(t('템플릿'), 'tpl-back', () => this.gallery());
    back.prepend(this.arrow());
    const body = el('div', 'd-body');
    const view = el('section', `d-view ${one.formats.includes('pptx') ? 'land' : 'port'}`);
    const big = el('div', 'd-big');
    const show = (i: number): void => {
      big.replaceChildren(image(one.previews[i], tx('{name} {n}쪽', { name: one.title, n: i + 1 })));
      [...pages.children].forEach((node, k) => node.classList.toggle('on', k === i));
    };
    const pages = el('div', 'd-pages');
    pages.hidden = one.previews.length < 2;
    one.previews.forEach((file, i) => {
      const b = btn('', '', () => show(i));
      b.setAttribute('aria-label', tx('{n}쪽', { n: i + 1 }));
      b.append(image(file, ''));
      pages.append(b);
    });
    show(0);
    view.append(big, pages);
    const others = this.list.templates.filter((each) => each.family === one.family);
    if (others.length > 1) {
      const row = el('div', 'd-themes');
      for (const other of others) {
        const b = btn('', other === one ? 'on' : '', () => this.detail(other));
        b.append(image(other.previews[0], ''), el('span', '', other.theme));
        row.append(b);
      }
      view.append(el('h4', '', t('다른 모양')), row);
    }
    body.append(view, this.form(one));
    this.element.replaceChildren(back, body);
    this.element.parentElement?.scrollTo(0, 0);
  }

  private form(one: Template): HTMLElement {
    const box = el('section', 'd-form');
    const name = el('h1', '', one.title);
    box.append(formatLabel(one), name, el('p', 'sub', t('적은 만큼만 채우고, 모르는 것은 AI가 묻습니다.')));
    one.questions.forEach((q, i) => {
      const label = el('label');
      const input = q.tall ? el('textarea') : el('input');
      input.value = this.answers[i] ?? '';
      input.placeholder = q.hint;
      input.addEventListener('input', () => (this.answers[i] = input.value));
      label.append(el('b', '', q.label), input);
      box.append(label);
    });

    const chips = el('div', 'd-files');
    const draw = (): void => {
      chips.replaceChildren(
        ...this.files.map((file) => {
          const chip = el('span', 'ask-chip');
          const x = btn('', 'chip-x', () => {
            this.files = this.files.filter((f) => f !== file);
            draw();
          });
          x.innerHTML = svg('close');
          x.setAttribute('aria-label', tx('{name} 빼기', { name: file.name }));
          chip.append(fileChip(file), x);
          return chip;
        }),
        btn(t('파일 붙이기'), 'btn', () => {
          void agentApi.pickAttachments().then((files) => {
            for (const f of files) {
              if (f.problem) notice(tx('{name}: 첨부하지 못합니다', { name: f.name }));
              else if (!this.files.some((o) => o.path === f.path)) this.files.push(f);
            }
            draw();
          });
        }),
      );
    };
    draw();
    box.append(el('b', 'd-label', t('참고할 자료')), chips);

    let format = one.formats[0];
    if (one.formats.length > 1) {
      const seg = el('div', 'seg');
      for (const f of one.formats) {
        const b = btn(f.toUpperCase(), f === format ? 'on' : '', () => {
          format = f;
          for (const other of seg.children) other.classList.toggle('on', other === b);
        });
        seg.append(b);
      }
      box.append(el('b', 'd-label', t('파일 형식')), seg);
    }

    const actions = el('div', 'd-actions');
    const run = async (ask: boolean): Promise<void> => {
      for (const b of [go, blank]) b.disabled = true;
      try {
        await this.hooks.start(one, format, ask ? requestText(one, this.answers) : null, ask ? this.files : []);
        if (ask) this.files = [];
      } catch {
        notice(t('템플릿을 받지 못했습니다. 인터넷 연결을 확인하고 다시 눌러 주세요'));
      } finally {
        for (const b of [go, blank]) b.disabled = false;
      }
    };
    const go = btn(t('AI에게 맡기기'), 'btn primary big', () => void run(true));
    const blank = btn(t('비워 둔 채 열기'), 'btn big', () => void run(false));
    const chip = el('span', 'agent-chip');
    chip.append(el('i'), this.hooks.agentName());
    actions.append(go, blank, chip);
    box.append(actions);
    return box;
  }

  private arrow(): HTMLElement {
    const mark = el('span', 'tpl-arrow');
    mark.innerHTML = svg('chevron-left');
    return mark;
  }
}
