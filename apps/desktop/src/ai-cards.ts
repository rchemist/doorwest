// 권한 카드·질문 카드와 도구 이름표.
import { agent, type Question, type ToolSummary } from './ai-client';
import { t, tx } from './i18n';
import { svg } from './icons';

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className = '',
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export function button(label: string, onClick: () => void, primary = false): HTMLButtonElement {
  const b = el('button', primary ? 'dw-btn primary' : 'dw-btn', label);
  b.type = 'button';
  b.addEventListener('click', onClick);
  return b;
}

/** SVG 아이콘 + 글자. */
export function iconLine(icon: string, label: string, className = 'ai-line'): HTMLElement {
  const line = el('div', className);
  const mark = el('span', 'ai-icon');
  mark.innerHTML = svg(icon);
  line.append(mark, el('span', '', label));
  return line;
}

const TOOL_LABELS: Record<string, () => string> = {
  open_documents: () => t('문서 목록·열기·저장'),
  template_fill: () => t('템플릿 채우기'),
  doc_create: () => t('새 문서 만들기'),
  doc_info: () => t('문서 정보 보기'),
  doc_outline: () => t('목차 보기'),
  doc_read: () => t('문서 읽기'),
  doc_find: () => t('문서에서 찾기'),
  doc_selection: () => t('선택한 곳 보기'),
  doc_write: () => t('문서에 쓰기'),
  doc_edit: () => t('문서 고치기'),
  doc_command: () => t('편집 명령'),
  doc_render: () => t('쪽 모양 확인'),
  doc_check: () => t('쪽 배치 점검'),
  doc_guide: () => t('도구 안내 읽기'),
  mail_send: () => t('메시지 보내기'),
  mail_check: () => t('메시지 확인'),
  mail_reply: () => t('메시지 답하기'),
  task_update: () => t('진행 알리기'),
  Read: () => t('파일 읽기'),
  Glob: () => t('파일 찾기'),
  Grep: () => t('파일 내용 찾기'),
  WebFetch: () => t('웹 페이지 읽기'),
  WebSearch: () => t('웹 검색'),
  AskUserQuestion: () => t('질문하기'),
};

export const toolLabel = (name: string): string => TOOL_LABELS[name]?.() ?? name;

/** doc_edit·doc_command의 op 이름을 사용자가 읽는 말로. 없는 이름은 "문서 고치기". */
const OP_LABELS: Record<string, () => string> = {
  replace_text: () => t('글자 바꾸기'),
  replace_all: () => t('모두 바꾸기'),
  fill_field: () => t('누름틀 채우기'),
  insert_field: () => t('누름틀 넣기'),
  insert_paragraphs: () => t('문단 넣기'),
  delete_paragraph: () => t('문단 지우기'),
  format_text: () => t('글자 모양'),
  format_paragraph: () => t('문단 모양'),
  format_cell: () => t('칸 모양'),
  set_style_format: () => t('스타일 서식'),
  apply_style: () => t('스타일 적용'),
  set_list: () => t('목록 모양'),
  insert_table: () => t('표 넣기'),
  edit_table: () => t('표 고치기'),
  set_cell_text: () => t('칸 글 바꾸기'),
  set_cells: () => t('표 칸 채우기'),
  set_cell_size: () => t('칸 크기'),
  set_table_border: () => t('표 테두리'),
  set_header_footer: () => t('머리말·꼬리말'),
  insert_footnote: () => t('각주 넣기'),
  page_setup: () => t('편집 용지'),
  insert_hyperlink: () => t('하이퍼링크'),
  add_bookmark: () => t('책갈피'),
  insert_equation: () => t('수식'),
  set_columns: () => t('다단'),
  insert_textbox: () => t('글상자'),
  insert_shape: () => t('도형'),
  new_page_number: () => t('새 쪽 번호'),
  set_page_border: () => t('쪽 테두리'),
  set_chart_data: () => t('차트 값'),
  list_commands: () => t('명령 보기'),
  select_text: () => t('글 선택'),
  run_command: () => t('편집 명령'),
};

const editsByOp = (tool: string): boolean => tool === 'doc_edit' || tool === 'doc_command';
const opLabel = (op: string): string => OP_LABELS[op]?.() ?? t('문서 고치기');

/** 도구 단계의 둘째 줄. */
export const stepDetail = (tool: string, summary: ToolSummary): string =>
  editsByOp(tool) ? opLabel(summary.text) : summaryText(summary);

/** 변경 카드의 한 항목. */
export function changeLabel(tool: string, summary: ToolSummary): string {
  if (editsByOp(tool)) return opLabel(summary.text);
  return `${tool === 'doc_write' ? t('쓰기') : toolLabel(tool)}, ${summaryText(summary)}`;
}

export function summaryText(summary: ToolSummary): string {
  return summary.blocks === undefined ? summary.text : tx('블록 {n}개', { n: summary.blocks });
}

export interface RequestCard {
  element: HTMLElement;
  /** CLI가 요청을 거둔 뒤(중단·턴 끝): 단추를 잠근다. */
  close(): void;
}

function settle(card: HTMLElement, outcome: string): void {
  if (card.classList.contains('settled')) return;
  card.classList.add('settled');
  for (const control of card.querySelectorAll<HTMLButtonElement | HTMLInputElement>('button, input, textarea')) {
    control.disabled = true;
  }
  card.append(el('div', 'ai-outcome', outcome));
}

/** 답을 보내고 결과를 카드에 적는다. 이미 닫힌 요청이면 그렇게 적는다. */
function reply(card: HTMLElement, outcome: string, send: Promise<boolean>): void {
  for (const control of card.querySelectorAll('button')) control.disabled = true;
  void send
    .then((known) => settle(card, known ? outcome : t('이미 닫힌 요청입니다')))
    .catch(() => settle(card, t('답을 보내지 못했습니다')));
}

export const ACTION_LABELS = {
  open: () => t('파일 열기'),
  overwrite: () => t('있는 파일 덮어쓰기'),
  discard: () => t('저장하지 않고 닫기'),
};

export function permissionCard(
  requestId: string,
  tool: string,
  summary: ToolSummary,
  sessionScope: boolean,
): RequestCard {
  const card = el('div', 'ai-card ai-permission');
  const what = summary.action ? ACTION_LABELS[summary.action]() : toolLabel(tool);
  card.append(iconLine('shield', tx('허용할까요: {tool}', { tool: what }), 'ai-card-title'));
  card.append(el('div', 'ai-detail ai-select', stepDetail(tool, summary)));
  const row = el('div', 'ai-buttons');
  row.append(
    button(t('이번만 허용'), () => reply(card, t('이번만 허용함'), agent.answer(requestId, true, 'once')), true),
  );
  if (sessionScope) {
    row.append(
      button(t('이 대화 동안 허용'), () =>
        reply(card, t('이 대화 동안 허용함'), agent.answer(requestId, true, 'session')),
      ),
    );
  }
  row.append(button(t('거부'), () => reply(card, t('거부함'), agent.answer(requestId, false))));
  card.append(row);
  return { element: card, close: () => settle(card, t('요청이 닫혔습니다')) };
}

/** "알아서 해 줘"의 답. 모델이 읽는 영어다. */
const DECIDE_FOR_ME = 'Decide for me: choose a sensible default yourself and keep going.';

const RECOMMENDED = /\s*[(（](?:recommended|추천)[)）]\s*$/i;

export function questionCard(requestId: string, questions: Question[]): RequestCard {
  const card = el('div', 'ai-card ai-question');
  card.append(iconLine('ai', t('몇 가지만 알려 주세요'), 'ai-card-title'));
  const readers = questions.map((question, index) => {
    const group = el('fieldset', 'ai-q');
    group.append(el('legend', '', question.question));
    const inputs = question.options.map((option) => {
      const label = el('label', 'ai-option');
      const input = el('input');
      input.type = question.multiSelect ? 'checkbox' : 'radio';
      input.name = `q-${requestId}-${index}`;
      input.value = option.label;
      const text = el('span');
      // 모델이 붙이는 "(Recommended)" 꼬리는 표지로 바꾼다. 답은 원래 글 그대로 보낸다.
      const name = question.boolean
        ? option.label === 'true'
          ? t('예')
          : t('아니오')
        : option.label.replace(RECOMMENDED, '');
      text.append(el('span', '', name));
      if (!question.boolean && name !== option.label) text.append(el('span', 'ai-tag', t('추천')));
      if (option.description) text.append(el('span', 'ai-option-note', option.description));
      label.append(input, text);
      group.append(label);
      // 목차 초안처럼 고르기 전에 봐야 하는 글. 고르기 칸 밖에 두어 읽고 긁어도 선택이 안 바뀐다.
      if (option.preview) group.append(el('pre', 'ai-preview ai-select', option.preview));
      return input;
    });
    const other = el('textarea', 'ai-other');
    other.rows = 1;
    other.placeholder = t('기타(직접 입력)');
    other.setAttribute('aria-label', t('기타(직접 입력)'));
    // 직접 입력을 쓰면 하나 고르기 질문의 선택은 푼다.
    other.addEventListener('input', () => {
      // 적는 만큼 키운다(상한은 CSS).
      other.style.height = 'auto';
      other.style.height = `${other.scrollHeight + 2}px`;
      if (!question.multiSelect && other.value) for (const input of inputs) input.checked = false;
    });
    for (const input of inputs) {
      input.addEventListener('change', () => {
        if (!question.multiSelect) other.value = '';
      });
    }
    group.append(other);
    card.append(group);
    return (): [string, string] => [
      question.question,
      [...inputs.filter((i) => i.checked).map((i) => i.value), other.value.trim()].filter(Boolean).join(', '),
    ];
  });

  const hint = el('div', 'ai-detail', t('답을 하나 이상 골라 주세요'));
  hint.hidden = true;
  const send = (answers: Array<[string, string]>, outcome: string): void => {
    reply(card, outcome, agent.answer(requestId, true, 'once', { answers: Object.fromEntries(answers) }));
  };
  const row = el('div', 'ai-buttons');
  row.append(
    button(
      t('답하기'),
      () => {
        const answers = readers.map((read) => read()).filter(([, value]) => value !== '');
        hint.hidden = answers.length > 0;
        if (answers.length === 0) return;
        send(answers, t('답했습니다'));
      },
      true,
    ),
    button(t('알아서 해 줘'), () =>
      send(
        questions.map((q) => [q.question, DECIDE_FOR_ME]),
        t('알아서 하도록 맡겼습니다'),
      ),
    ),
  );
  card.append(hint, row);
  return { element: card, close: () => settle(card, t('요청이 닫혔습니다')) };
}
