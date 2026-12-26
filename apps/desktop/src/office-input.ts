// Office 탭 입력의 순수한 규칙: 맥·Windows 키를 LibreOfficeKit 키 코드로, IME 조합을 확장 글 입력으로,
// 엔진의 상태 알림과 "저장할 것이 있는가"를 읽는다. DOM 없이 시험한다(fixtures/office-input.test.mjs).

import { isWindows } from './platform.ts';

/** com.sun.star.awt.Key 값과 vcl의 조합키 비트(MOD1은 맥의 ⌘·Windows의 Ctrl, MOD2는 ⌥·Alt). */
export const KEY = {
  down: 1024,
  up: 1025,
  left: 1026,
  right: 1027,
  home: 1028,
  end: 1029,
  pageUp: 1030,
  pageDown: 1031,
  enter: 1280,
  escape: 1281,
  tab: 1282,
  backspace: 1283,
  delete: 1286,
  f2: 769,
  shift: 0x1000,
  mod1: 0x2000,
  mod2: 0x4000,
  mod3: 0x8000,
} as const;

const NAMED: Record<string, { code: number; char: number }> = {
  ArrowDown: { code: KEY.down, char: 0 },
  ArrowUp: { code: KEY.up, char: 0 },
  ArrowLeft: { code: KEY.left, char: 0 },
  ArrowRight: { code: KEY.right, char: 0 },
  Home: { code: KEY.home, char: 0 },
  End: { code: KEY.end, char: 0 },
  PageUp: { code: KEY.pageUp, char: 0 },
  PageDown: { code: KEY.pageDown, char: 0 },
  Enter: { code: KEY.enter, char: 13 },
  Escape: { code: KEY.escape, char: 0 },
  Tab: { code: KEY.tab, char: 9 },
  Backspace: { code: KEY.backspace, char: 0 },
  Delete: { code: KEY.delete, char: 0 },
  F2: { code: KEY.f2, char: 0 },
};

/** 엔진에 보내는 입력 하나(Rust의 Input과 같은 모양). */
export type OfficeInput =
  | { type: 'key'; char: number; code: number }
  | { type: 'text'; end: boolean; text: string }
  | { type: 'mouse'; kind: number; x: number; y: number; count: number; buttons: number; modifier: number }
  | { type: 'uno'; command: string; args?: string };

export interface KeyLike {
  key: string;
  code?: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  isComposing: boolean;
}

/** ⌘+글자 가운데 메뉴에 없는 것. 나머지 ⌘ 단축키는 네이티브 메뉴가 받는다. */
const COMMAND_KEYS: Record<string, string> = {
  a: '.uno:SelectAll',
  b: '.uno:Bold',
  i: '.uno:Italic',
  u: '.uno:Underline',
};

export const modifierBits = (
  e: Pick<KeyLike, 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>,
  windows = isWindows,
): number =>
  (e.shiftKey ? KEY.shift : 0) |
  ((windows ? e.ctrlKey : e.metaKey) ? KEY.mod1 : 0) |
  (e.altKey ? KEY.mod2 : 0) |
  (!windows && e.ctrlKey ? KEY.mod3 : 0);

/**
 * keydown 하나. null이면 손대지 않는다 — 글자는 입력 칸의 input·조합 사건으로 받고(자판
 * 배열과 IME를 따른다), 남는 ⌘ 단축키는 메뉴가 받는다.
 */
export function keyInput(e: KeyLike, windows = isWindows): OfficeInput | null {
  // 조합 중의 키(⌫·화살표 포함)는 IME의 것이다.
  if (e.isComposing) return null;
  const named = NAMED[e.key];
  if (!named) {
    const [main, other] = windows ? [e.ctrlKey, e.metaKey] : [e.metaKey, e.ctrlKey];
    if (!main || other || e.altKey || e.shiftKey) return null;
    // Windows에서 한글 입력 상태의 Ctrl+글자는 key가 글자가 아닐 수 있어 자판 자리를 본다.
    const letter = windows && /^Key[A-Z]$/.test(e.code ?? '') ? e.code!.slice(3) : e.key;
    const command = COMMAND_KEYS[letter.toLowerCase()];
    return command ? { type: 'uno', command } : null;
  }
  let code = named.code;
  let bits = e.shiftKey ? KEY.shift : 0;
  if (windows) {
    // Windows의 Ctrl+←→·Ctrl+⌫는 낱말, Ctrl+Home·End는 문서 처음·끝 — 엔진의 MOD1 그대로다.
    if (e.ctrlKey) bits |= KEY.mod1;
    if (e.altKey) bits |= KEY.mod2;
  } else if (e.metaKey) {
    // 맥 관례: ⌘←→ 줄 처음·끝, ⌘↑↓ 문서 처음·끝, ⌘⌫ 앞 문장까지 지우기.
    if (code === KEY.left) code = KEY.home;
    else if (code === KEY.right) code = KEY.end;
    else if (code === KEY.up) (code = KEY.home), (bits |= KEY.mod1);
    else if (code === KEY.down) (code = KEY.end), (bits |= KEY.mod1);
    else if (code === KEY.backspace) bits |= KEY.mod1 | KEY.shift;
    else bits |= KEY.mod1;
  } else if (e.altKey) {
    // ⌥←→·⌥⌫는 낱말 단위 — 엔진에서는 MOD1이다.
    bits |= code === KEY.left || code === KEY.right || code === KEY.backspace || code === KEY.delete ? KEY.mod1 : KEY.mod2;
  }
  if (!windows && e.ctrlKey) bits |= KEY.mod3;
  return { type: 'key', char: named.char, code: code | bits };
}

/**
 * 입력 칸에 확정돼 들어온 글. ASCII는 키로(시트의 칸 입력·자동 완성이 살아 있게), 그 밖은
 * 확장 글 입력으로 보낸다.
 */
export function textInputs(text: string): OfficeInput[] {
  const out: OfficeInput[] = [];
  let wide = '';
  const flush = () => {
    if (!wide) return;
    out.push({ type: 'text', end: false, text: wide }, { type: 'text', end: true, text: wide });
    wide = '';
  };
  for (const ch of text.replace(/\r\n?/g, '\n')) {
    const code = ch.codePointAt(0)!;
    if (code >= 128) {
      wide += ch;
      continue;
    }
    flush();
    if (ch === '\n') out.push({ type: 'key', char: 13, code: KEY.enter });
    else if (ch === '\t') out.push({ type: 'key', char: 9, code: KEY.tab });
    else out.push({ type: 'key', char: code, code: 0 });
  }
  flush();
  return out;
}

/** compositionupdate: 조합 중인 글을 문서 안에 밑줄로 보인다. */
export const composingInputs = (text: string): OfficeInput[] => [{ type: 'text', end: false, text }];

/** compositionend: 확정한다. 빈 글이면 조합을 거둔다. */
export const composedInputs = (text: string): OfficeInput[] => [
  { type: 'text', end: false, text },
  { type: 'text', end: true, text },
];

/** input 사건(조합이 아닐 때). 조합이 낸 것은 composition 사건이 이미 보냈다. */
export function inputEventInputs(inputType: string, data: string | null): OfficeInput[] {
  if (inputType === 'insertText' || inputType === 'insertReplacementText') return textInputs(data ?? '');
  if (inputType === 'insertLineBreak' || inputType === 'insertParagraph') return textInputs('\n');
  return [];
}

/** 문서를 바꿀 수 있는 입력인가(자리 옮기기·고르기는 아니다). */
export function mayEdit(input: OfficeInput): boolean {
  if (input.type === 'text') return input.text !== '';
  if (input.type === 'mouse') return false;
  if (input.type === 'uno') return !READ_ONLY_COMMANDS.has(input.command);
  const code = input.code & 0x0fff;
  if (input.code & (KEY.mod1 | KEY.mod3) && code !== KEY.backspace && code !== KEY.delete && code !== KEY.enter) {
    return false;
  }
  return input.char !== 0 || code === KEY.backspace || code === KEY.delete;
}

const READ_ONLY_COMMANDS = new Set([
  '.uno:SelectAll',
  '.uno:Copy',
  '.uno:ExecuteSearch',
  // 칸을 고를 뿐이다(지난 버전 비교에서 바뀐 칸으로 간다).
  '.uno:GoToCell',
  '.uno:GoToStartOfDoc',
  '.uno:Modified',
  // 되돌리기가 저장한 상태로 돌아갈 수 있다 — 바뀜 여부는 엔진의 알림을 따른다.
  '.uno:Undo',
  '.uno:Redo',
]);

/** ".uno:Bold=true" 또는 {"commandName":…,"state":…}. */
export function parseState(text: string): { command: string; value: string } | null {
  if (text.startsWith('{')) {
    try {
      const data = JSON.parse(text) as { commandName?: unknown; state?: unknown };
      if (typeof data.commandName !== 'string') return null;
      return { command: data.commandName, value: String(data.state ?? '') };
    } catch {
      return null;
    }
  }
  const at = text.indexOf('=');
  return at > 0 ? { command: text.slice(0, at), value: text.slice(at + 1) } : null;
}

/**
 * 저장할 것이 있는가. 엔진의 ModifiedStatus는 늦게 오므로, 보낸 편집 입력도 함께 센다
 * (치고 바로 ⌘S 해도 저장을 건너뛰지 않는다).
 */
export class DirtyState {
  private engine = false;
  private pending = false;
  private edits = 0;
  /** 엔진이 죽은 때의 표시. 그 전에 뜬 저장은 지금 문서와 상관이 없다. */
  private lostAt = 0;
  /** 되돌리기로 다시 실은 문서 — 엔진은 깨끗하다고 알려도 파일과 다를 수 있다. */
  private held = false;

  get dirty(): boolean {
    return this.engine || this.pending || this.held;
  }

  /** 저장할 때까지 바뀜으로 둔다. */
  hold(): void {
    this.held = true;
    this.edits += 1;
  }

  edited(): void {
    this.pending = true;
    this.edits += 1;
  }

  /**
   * 되돌리기·다시 실행을 보냈다. 저장하는 사이였으면 그 저장으로 깨끗해지지 않는다. 슬라이드 엔진은
   * 저장한 뒤의 되돌리기를 바뀜으로 알리지 않으므로 저장할 때까지 바뀜으로 둔다. 글·시트는 엔진의
   * 알림을 따른다. `state`는 그 명령의 상태 알림.
   */
  historyMoved(slides: boolean, state: string | undefined): void {
    if (slides && state !== 'disabled') this.held = true;
    this.edits += 1;
  }

  engineModified(modified: boolean): void {
    this.engine = modified;
    if (!modified) this.pending = false;
  }

  /** 엔진이 죽어 고친 것이 사라졌다. 표시를 올려 그 전에 뜬 저장·읽기가 낡게 한다. */
  discard(): void {
    this.engine = false;
    this.pending = false;
    this.held = false;
    this.edits += 1;
    this.lostAt = this.edits;
  }

  /** 저장할 바이트를 뜨기 직전의 표시. */
  mark(): number {
    return this.edits;
  }

  /**
   * mark 뒤로 편집이 없었으면 깨끗해진다(그때 참 — 엔진의 표시도 내려야 한다). 있었으면 다음 저장까지
   * 바뀜으로 둔다. 그 사이 되돌려 앞서 저장한 내용이 되면 엔진은 깨끗하다고 알리지만 파일은 다르다.
   */
  saved(mark: number): boolean {
    if (mark !== this.edits) {
      if (mark >= this.lostAt) this.held = true;
      return false;
    }
    this.engine = false;
    this.pending = false;
    this.held = false;
    return true;
  }
}

/** 시트 머리글 한 칸. 자리는 엔진 픽셀(지금 배율의 타일 픽셀). */
export interface Header {
  label: string;
  start: number;
  end: number;
}

/**
 * `.uno:ViewRowColumnHeaders`의 JSON. 각 항목의 size는 그 칸이 끝나는 자리이고, 첫 항목은
 * 보이는 범위가 시작하는 자리만 알린다.
 */
export function parseHeaders(json: string): { columns: Header[]; rows: Header[] } {
  const read = (list: unknown): Header[] => {
    if (!Array.isArray(list)) return [];
    const items = list as Array<{ text?: unknown; size?: unknown }>;
    const out: Header[] = [];
    for (let i = 1; i < items.length; i += 1) {
      const start = Number(items[i - 1].size);
      const end = Number(items[i].size);
      if (end > start) out.push({ label: String(items[i].text ?? ''), start, end });
    }
    return out;
  };
  try {
    const data = JSON.parse(json) as { columns?: unknown; rows?: unknown };
    return { columns: read(data.columns), rows: read(data.rows) };
  } catch {
    return { columns: [], rows: [] };
  }
}

/** `.uno:CharFontName`의 JSON에서 글꼴 이름. */
export function parseFonts(json: string): string[] {
  try {
    const values = (JSON.parse(json) as { commandValues?: Record<string, unknown> }).commandValues;
    return values ? Object.keys(values).sort((a, b) => a.localeCompare(b)) : [];
  } catch {
    return [];
  }
}
