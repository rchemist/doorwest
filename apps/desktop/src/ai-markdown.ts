// 에이전트 답의 마크다운을 DOM 노드로만 만든다(문단·제목·목록·표·굵게·코드). 글은 textContent로만
// 넣으므로 답에 섞인 HTML·링크는 글자 그대로 보인다.

function el<K extends keyof HTMLElementTagNameMap>(tag: K, text?: string): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  return node;
}

/** `**굵게**`와 `` `코드` ``만 푼다. */
function inline(parent: HTMLElement, text: string): void {
  for (const part of text.split(/(`[^`\n]+`|\*\*[^\n]+?\*\*)/)) {
    if (!part) continue;
    if (part.length > 2 && part.startsWith('`') && part.endsWith('`')) {
      parent.append(el('code', part.slice(1, -1)));
    } else if (part.length > 4 && part.startsWith('**') && part.endsWith('**')) {
      const strong = el('strong');
      inline(strong, part.slice(2, -2));
      parent.append(strong);
    } else {
      parent.append(part);
    }
  }
}

/** 표 한 줄을 칸으로 나눈다. `\|`는 칸 나눔이 아니라 글자다. 양 끝의 `|`는 뺀다. */
function cells(line: string): string[] {
  const parts = line.trim().split(/(?<!\\)\|/);
  if (parts[0] === '') parts.shift();
  if (parts.length && parts[parts.length - 1] === '') parts.pop();
  return parts.map((part) => part.replaceAll('\\|', '|').trim());
}

/** 제목 줄 아래의 `|---|:--:|` 줄이면 열마다의 정렬, 아니면 null. */
function delimiter(line: string | undefined): string[] | null {
  if (line === undefined || !line.includes('|')) return null;
  const parts = cells(line);
  if (!parts.length || !parts.every((part) => /^:?-+:?$/.test(part))) return null;
  return parts.map((part) => (part.endsWith(':') ? (part.startsWith(':') ? 'center' : 'right') : ''));
}

function tableRow(tag: 'th' | 'td', texts: string[], align: string[]): HTMLElement {
  const row = el('tr');
  // 칸 수는 제목 줄을 따른다(모자라면 빈 칸, 남으면 버린다).
  align.forEach((side, column) => {
    const cell = el(tag);
    if (side) cell.style.textAlign = side;
    inline(cell, texts[column] ?? '');
    row.append(cell);
  });
  return row;
}

/** 들여쓰기 너비(탭은 네 칸). */
const width = (space: string): number => space.replaceAll('\t', '    ').length;

export function renderMarkdown(source: string): DocumentFragment {
  const out = document.createDocumentFragment();
  let paragraph: HTMLElement | null = null;
  // 열린 목록들. 뒤의 것이 더 깊은 단계다.
  let lists: { indent: number; tag: string; node: HTMLElement }[] = [];
  let code: string[] | null = null;
  const flushCode = (): void => {
    if (code === null) return;
    const pre = el('pre');
    pre.append(el('code', code.join('\n')));
    out.append(pre);
    code = null;
  };
  const lines = source.split('\n');
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^\s*```/.test(line)) {
      if (code === null) code = [];
      else flushCode();
      paragraph = null;
      lists = [];
      continue;
    }
    if (code !== null) {
      code.push(line);
      continue;
    }
    const item = /^(\s*)(?:([-*+])|(\d+)[.)])\s+(.*)$/.exec(line);
    const heading = /^\s{0,3}#{1,6}\s+(.*)$/.exec(line);
    const align = line.includes('|') ? delimiter(lines[i + 1]) : null;
    if (align && cells(line).length === align.length) {
      const head = el('thead');
      head.append(tableRow('th', cells(line), align));
      const body = el('tbody');
      for (i += 2; i < lines.length && lines[i].includes('|'); i += 1) {
        body.append(tableRow('td', cells(lines[i]), align));
      }
      i -= 1;
      const table = el('table');
      table.append(head, body);
      // 넓은 표는 패널 안에서 옆으로 민다.
      const wrap = el('div');
      wrap.className = 'ai-table';
      wrap.append(table);
      out.append(wrap);
      paragraph = null;
      lists = [];
    } else if (item) {
      const indent = width(item[1]);
      const tag = item[2] ? 'ul' : 'ol';
      // 두 칸보다 적은 들여쓰기 차이는 같은 단계다.
      while (lists.length && indent < lists[lists.length - 1].indent - 1) lists.pop();
      let top = lists[lists.length - 1];
      const nested = top !== undefined && indent > top.indent + 1;
      if (!top || nested || top.tag !== tag) {
        if (top && !nested) lists.pop();
        const node = document.createElement(tag);
        if (item[3] && item[3] !== '1') node.setAttribute('start', item[3]);
        const parent = lists[lists.length - 1];
        ((parent?.node.lastElementChild as HTMLElement | null) ?? out).append(node);
        top = { indent, tag, node };
        lists.push(top);
      }
      const li = el('li');
      inline(li, item[4]);
      top.node.append(li);
      paragraph = null;
    } else if (heading) {
      const h = el('h4');
      inline(h, heading[1]);
      out.append(h);
      paragraph = null;
      lists = [];
    } else if (line.trim() === '') {
      // 목록은 빈 줄을 지나 이어질 수 있다(들여 쓴 하위 항목).
      paragraph = null;
    } else if (lists.length && width(/^\s*/.exec(line)![0]) > lists[lists.length - 1].indent + 1) {
      // 항목 아래 들여 쓴 설명 줄.
      const li = lists[lists.length - 1].node.lastElementChild as HTMLElement;
      li.append(el('br'));
      inline(li, line.trim());
    } else {
      if (paragraph === null) {
        paragraph = el('p');
        out.append(paragraph);
      } else {
        paragraph.append(el('br'));
      }
      inline(paragraph, line);
      lists = [];
    }
  }
  flushCode();
  return out;
}
