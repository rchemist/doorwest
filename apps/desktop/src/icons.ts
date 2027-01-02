// 화면 아이콘: 모두 인라인 SVG(이모지·기호 문자를 아이콘으로 쓰지 않는다).
// 16×16 격자, currentColor 스트로크라 CSS로 색을 따라 간다.
function icon(body: string, filled = false): string {
  const stroke = filled
    ? 'fill="currentColor" stroke="none"'
    : 'fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"';
  return `<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" ${stroke}>${body}</svg>`;
}

/** 큰 도구 상자용 20×20 아이콘(목업의 큰 아이콘 + 글자 형태). */
function bigIcon(body: string): string {
  return `<svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
}

const BOLD = icon(
  '<path d="M5 2.5h3.6a2.6 2.6 0 0 1 0 5.2H5Z"/><path d="M5 7.7h4.2a2.9 2.9 0 0 1 0 5.8H5Z"/><path d="M5 2.5v11"/>',
);
const ITALIC = icon(
  '<path d="M6.5 2.5h5"/><path d="M4.5 13.5h5"/><path d="M9.6 2.5 6.4 13.5"/>',
);
const UNDERLINE = icon(
  '<path d="M4.5 2v5.5a3.5 3.5 0 0 0 7 0V2"/><path d="M3.5 14h9"/>',
);
const STRIKE = icon(
  '<path d="M4 4.5c2.5-1 5.5-1 8 0"/><path d="M4.5 8h7"/><path d="M4 11.5c2.5 1 5.5 1 8 0"/><path d="M2.5 8h11"/>',
);
const ALIGN_LEFT = icon('<path d="M2.5 3.5h11"/><path d="M2.5 6.5h7"/><path d="M2.5 9.5h11"/><path d="M2.5 12.5h7"/>');
const ALIGN_CENTER = icon('<path d="M2.5 3.5h11"/><path d="M4.5 6.5h7"/><path d="M2.5 9.5h11"/><path d="M4.5 12.5h7"/>');
const ALIGN_RIGHT = icon('<path d="M2.5 3.5h11"/><path d="M6.5 6.5h7"/><path d="M2.5 9.5h11"/><path d="M6.5 12.5h7"/>');
const ALIGN_JUSTIFY = icon('<path d="M2.5 3.5h11"/><path d="M2.5 6.5h11"/><path d="M2.5 9.5h11"/><path d="M2.5 12.5h11"/>');
const TEXT_COLOR = icon(
  '<path d="M4 3.5 8 13l4-9.5"/><path d="M5.2 10h5.6"/><path d="M3 14.5h10"/>',
);
const HIGHLIGHT = icon(
  '<path d="M9.5 2.5 13.5 6.5 7 13H3V9Z"/><path d="M3 13.5h10"/>',
);
const LINE_SPACING = icon(
  '<path d="M2.5 4h8"/><path d="M2.5 8h8"/><path d="M2.5 12h8"/><path d="M12 3.5v9"/><path d="M10.5 10.5 12 12.5l1.5-2"/>',
);
const BULLET = icon(
  '<path d="M6 4h8"/><path d="M6 8h8"/><path d="M6 12h8"/><circle cx="3" cy="4" r="0.9"/><circle cx="3" cy="8" r="0.9"/><circle cx="3" cy="12" r="0.9"/>',
);
const NUMBERING = icon(
  '<path d="M6.5 4h7"/><path d="M6.5 8h7"/><path d="M6.5 12h7"/><path d="M2.5 3.5 4 4v2"/><path d="M2.5 8.5h1.2l-.9 2h1"/>',
);
const INDENT_OUT = icon(
  '<path d="M2.5 4h11"/><path d="M6.5 8h7"/><path d="M6.5 12h7"/><path d="M4.5 5.5 2.5 8l2 2.5"/>',
);
const INDENT_IN = icon(
  '<path d="M2.5 4h11"/><path d="M6.5 8h7"/><path d="M6.5 12h7"/><path d="M2.5 5.5l2 2.5-2 2.5"/>',
);
const SIZE_UP = icon('<path d="M2.5 12.5 8 5l5.5 7.5"/><path d="M11.5 3.5h2v2"/>');
const SIZE_DOWN = icon('<path d="M2.5 3.5 8 11l5.5-7.5"/><path d="M11.5 12.5h2v-2"/>');
const UNDO = icon('<path d="M3.5 6.5h6a3.5 3.5 0 0 1 0 7H6"/><path d="M6 3.5 3 6.5l3 3"/>');
const REDO = icon('<path d="M12.5 6.5h-6a3.5 3.5 0 0 0 0 7H10"/><path d="M10 3.5l3 3-3 3"/>');
const FIND = icon('<circle cx="7" cy="7" r="4"/><path d="m10.2 10.2 3 3"/>');
const CLOSE = icon('<path d="m4 4 8 8"/><path d="m12 4-8 8"/>');
const FOLDER = icon(
  '<path d="M2.5 4.5a1 1 0 0 1 1-1h3l1.5 1.8h4.5a1 1 0 0 1 1 1v6.2a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1Z"/>',
);
const DOC = icon('<path d="M4 2.5h5.2L12.5 6v7.5H4Z"/><path d="M9 2.5V6h3.5"/>');
const REMOVE = icon('<circle cx="8" cy="8" r="5.5"/><path d="m5.8 5.8 4.4 4.4"/><path d="m10.2 5.8-4.4 4.4"/>');
const AI = icon(
  '<path d="M8 2.5 9.4 6l3.5 1.4L9.4 8.9 8 12.4 6.6 8.9 3.1 7.4 6.6 6Z"/>',
  true,
);
const CHEVRON = icon('<path d="m5 6 3 3 3-3"/>');
const PLUS = icon('<path d="M8 3v10"/><path d="M3 8h10"/>');
const SHIELD = icon(
  '<path d="M8 2.5 12.5 4.5v4c0 3-2 5-4.5 6-2.5-1-4.5-3-4.5-6v-4Z"/><path d="M8 8v.5"/>',
);
const INSERT_MODE = icon('<path d="M3 8h10"/><path d="M9.5 5.5 12 8l-2.5 2.5"/><path d="M13.5 3.5v9"/>');

// ── 큰 도구 상자 아이콘(20×20, 목업 순서) ──────────────────
const TB_SAVE = bigIcon('<path d="M4.5 3.5h10l3 3v10h-13Z"/><path d="M7.5 3.5v4.5h6V3.5"/><path d="M7.5 16.5v-5h5v5"/>');
const TB_PRINT = bigIcon('<path d="M6.5 8V3.5h7V8"/><path d="M6.5 14.5H4v-6.5h12V14.5h-2.5"/><path d="M6.5 12.5h7v4h-7Z"/>');
const TB_PDF = bigIcon('<path d="M3.5 16.5h13"/><path d="M6 13.5l7.5-7.5 2.5 2.5-7.5 7.5H6Z"/>');
const TB_COPY = bigIcon('<rect x="7.5" y="7.5" width="9" height="9" rx="1"/><path d="M12.5 7.5v-4h-9v9h4"/>');
const TB_PASTE = bigIcon('<rect x="4.5" y="4.5" width="11" height="12" rx="1"/><path d="M7.5 2.5h5v3h-5Z"/>');
const TB_FORMAT_COPY = bigIcon('<path d="M3.5 16.5l5-5"/><path d="M11.5 3.5l5 5-6.5 6.5-5-5Z"/>');
const TB_TABLE = bigIcon('<rect x="2.5" y="4.5" width="15" height="11" rx="1"/><path d="M2.5 9h15M2.5 12.5h15M7.5 4.5v11M12.5 4.5v11"/>');
const TB_IMAGE = bigIcon('<rect x="2.5" y="4.5" width="15" height="11" rx="1"/><circle cx="7.5" cy="9" r="1.6"/><path d="M17.5 13.5l-4-4-7 6.5"/>');
const TB_TEXTBOX = bigIcon('<rect x="3.5" y="5.5" width="13" height="9" rx="1"/><path d="M6.5 9h7M6.5 11.5h4"/>');
const TB_SHAPE = bigIcon('<circle cx="6.8" cy="7.8" r="3.2"/><rect x="9" y="9" width="7.5" height="7.5" rx="1"/>');
const TB_FOOTNOTE = bigIcon('<path d="M4.5 16V3.5"/><path d="M4.5 3.5h7.5l-1.8 3 1.8 3H4.5"/>');
const TB_PAGE_NUM = bigIcon('<rect x="4.5" y="2.5" width="11" height="15" rx="1"/><path d="M7.5 13.5h5"/>');
const TB_HEADER = bigIcon('<rect x="4.5" y="2.5" width="11" height="15" rx="1"/><path d="M6.5 6.5h7"/>');
const TB_PAGE_SETUP = bigIcon('<rect x="3.5" y="2.5" width="13" height="15" rx="1"/><path d="M3.5 7h13M6.5 2.5v15"/>');
const TB_SPELL = bigIcon('<path d="M3.5 6h8"/><path d="M3.5 10h6"/><path d="M3.5 14h7"/><path d="M12.5 11.5l1.7 1.7 3.5-4"/>');
const TB_PRIVACY = bigIcon('<path d="M10 2.5l6.5 3v4c0 4-2.8 6.5-6.5 7.5C6.3 16 3.5 13.5 3.5 9.5v-4Z"/><path d="M7.5 10l1.8 1.8 3.2-3.6"/>');
const TB_CUT = bigIcon('<circle cx="6" cy="14.5" r="2.2"/><circle cx="14" cy="14.5" r="2.2"/><path d="M7.6 13 14.5 3.5"/><path d="M12.4 13 5.5 3.5"/>');
const TB_CHAR_SHAPE = bigIcon('<path d="M3.5 16.5 8.5 3.5h1l5 13"/><path d="M5.5 11.5h7"/><path d="M14.5 16.5h3"/>');
const TB_PARA_SHAPE = bigIcon('<path d="M8.5 16.5v-13h5"/><path d="M12 3.5v13"/><path d="M8.5 3.5a3.5 3.5 0 0 0 0 7"/>');
const TB_LINK = bigIcon('<path d="M8.5 11.5a3.2 3.2 0 0 0 4.6 0l2.6-2.6a3.2 3.2 0 0 0-4.6-4.6l-1 1"/><path d="M11.5 8.5a3.2 3.2 0 0 0-4.6 0l-2.6 2.6a3.2 3.2 0 0 0 4.6 4.6l1-1"/>');
const TB_FOOTER = bigIcon('<rect x="4.5" y="2.5" width="11" height="15" rx="1"/><path d="M6.5 14h7"/>');
const TB_CTRL_MARK = bigIcon('<path d="M11 3.5v13"/><path d="M14.5 3.5v13"/><path d="M16.5 3.5H9a3.5 3.5 0 0 0 0 7h2"/>');
const TB_FIND = bigIcon('<circle cx="8.5" cy="8.5" r="5"/><path d="M12.2 12.2 16.5 16.5"/>');
const TB_MEMO = bigIcon('<path d="M3.5 4.5h13v8.5H8l-4.5 3.5Z"/>');

/** 이름으로 아이콘 SVG를 돌려준다. 없는 이름은 빈 문자열. */
export function svg(name: string): string {
  const table: Record<string, string> = {
    bold: BOLD,
    italic: ITALIC,
    underline: UNDERLINE,
    strike: STRIKE,
    'text-color': TEXT_COLOR,
    highlight: HIGHLIGHT,
    'line-spacing': LINE_SPACING,
    bullet: BULLET,
    numbering: NUMBERING,
    'indent-out': INDENT_OUT,
    'indent-in': INDENT_IN,
    'align-left': ALIGN_LEFT,
    'align-center': ALIGN_CENTER,
    'align-right': ALIGN_RIGHT,
    'align-justify': ALIGN_JUSTIFY,
    'size-up': SIZE_UP,
    'size-down': SIZE_DOWN,
    undo: UNDO,
    redo: REDO,
    find: FIND,
    'clock': icon('<circle cx="8" cy="8" r="5.8"/><path d="M8 4.8V8l2.3 1.4"/>'),
    'h-save': icon('<path d="M3 2.5h8l2 2v9H3Z"/><path d="M5 2.5v3.5h5V2.5M5 13.5V9h6v4.5"/>'),
    'h-back': icon('<path d="M5.5 3.5 2.5 6.5l3 3"/><path d="M2.5 6.5H10a3.5 3.5 0 0 1 0 7H7"/>'),
    'h-inbox': icon('<path d="M2.5 9.5 4 3h8l1.5 6.5V13h-11Z"/><path d="M2.5 9.5H6l1 1.5h2l1-1.5h3.5"/>'),
    'tag': icon('<path d="M2.5 2.5h5l6 6-5 5-6-6Z"/><path d="M5.5 5.5v.1"/>'),
    'eye': icon('<path d="M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8Z"/><circle cx="8" cy="8" r="2"/>'),
    'compare': icon('<path d="M2.5 3h4.5v10H2.5ZM9 3h4.5v10H9Z"/>'),
    'h-copy': icon('<path d="M6 6h7.5v7.5H6Z"/><path d="M10 6V2.5H2.5V10H6"/>'),
    'lock': icon('<path d="M3.5 7h9v6.5h-9Z"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/>'),
    'trash': icon('<path d="M3 4.5h10M6 4.5v-2h4v2M4.5 4.5l.6 9h5.8l.6-9"/>'),
    close: CLOSE,
    folder: FOLDER,
    doc: DOC,
    remove: REMOVE,
    ai: AI,
    chevron: CHEVRON,
    plus: PLUS,
    shield: SHIELD,
    'agent-absent': icon('<circle cx="8" cy="8" r="5.5" stroke-dasharray="2.2 2.2"/>'),
    'agent-available': icon('<circle cx="8" cy="8" r="5.5"/><path d="M8 5.5v5"/><path d="M5.5 8h5"/>'),
    'agent-connected': icon('<circle cx="8" cy="8" r="5.5"/><path d="m5.5 8.2 1.8 1.8 3.4-3.6"/>'),
    'agent-warning': icon('<path d="M8 2.5 14 13H2Z"/><path d="M8 6.5v3"/><path d="M8 11.3v.1"/>'),
    'insert-mode': INSERT_MODE,
    spinner: icon('<path d="M8 2.5a5.5 5.5 0 1 1-5.5 5.5"/>'),
    paperclip: icon('<path d="M12.5 7.5 8 12a3 3 0 0 1-4.2-4.2l5-5a2 2 0 0 1 2.8 2.8l-5 5a1 1 0 0 1-1.4-1.4L9.7 4.7"/>'),
    check: icon('<path d="m3.5 8.5 3 3 6-7"/>'),
    home: icon('<path d="M2.5 7.2 8 2.8l5.5 4.4V13a.5.5 0 0 1-.5.5H9.5V10h-3v3.5H3a.5.5 0 0 1-.5-.5Z"/>'),
    chat: icon('<path d="M2.5 4.5a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H7l-3 2.5v-2.5h-.5a1 1 0 0 1-1-1Z"/>'),
    'chevron-left': icon('<path d="m9.8 3.5-4.5 4.5 4.5 4.5"/>'),
    'arrow-right': icon('<path d="M3 8h9"/><path d="M8.5 4.5 12 8l-3.5 3.5"/>'),
    sparkle: icon(
      '<path d="M8 1.5l1.4 3.6L13 6.5 9.4 7.9 8 11.5 6.6 7.9 3 6.5l3.6-1.4z"/><path d="M12.5 10.5l.6 1.4 1.4.6-1.4.6-.6 1.4-.6-1.4-1.4-.6 1.4-.6z"/>',
      true,
    ),
    'tb-save': TB_SAVE,
    'tb-print': TB_PRINT,
    'tb-pdf': TB_PDF,
    'tb-copy': TB_COPY,
    'tb-paste': TB_PASTE,
    'tb-format-copy': TB_FORMAT_COPY,
    'tb-table': TB_TABLE,
    'tb-image': TB_IMAGE,
    'tb-textbox': TB_TEXTBOX,
    'tb-shape': TB_SHAPE,
    'tb-footnote': TB_FOOTNOTE,
    'tb-page-num': TB_PAGE_NUM,
    'tb-header': TB_HEADER,
    'tb-page-setup': TB_PAGE_SETUP,
    'tb-spell': TB_SPELL,
    'tb-cut': TB_CUT,
    'tb-char-shape': TB_CHAR_SHAPE,
    'tb-para-shape': TB_PARA_SHAPE,
    'tb-link': TB_LINK,
    'tb-footer': TB_FOOTER,
    'tb-ctrl-mark': TB_CTRL_MARK,
    'tb-find': TB_FIND,
    up: icon('<path d="m4 10 4-4 4 4"/>'),
    down: icon('<path d="m4 6 4 4 4-4"/>'),
    'tb-privacy': TB_PRIVACY,
    'tb-memo': TB_MEMO,
  };
  return table[name] ?? '';
}

/** 작은 단추를 만든다. title은 이미 t()를 지난 문구를 받는다. */
export function iconButton(name: string, title: string): HTMLButtonElement {
  const b = document.createElement('button');
  b.className = 'tb-btn';
  b.type = 'button';
  b.title = title;
  b.setAttribute('aria-label', title);
  b.innerHTML = svg(name);
  return b;
}
