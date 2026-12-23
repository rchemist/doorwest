// AI 패널의 마크다운 그리기(표·제목·목록·굵게·코드, HTML 끼워 넣기 방지)와 자동 스크롤 규칙.
import assert from 'node:assert/strict';
import { test } from 'node:test';

// DOM 대신 쓰는 최소 노드. innerHTML을 쓰면 시험이 실패한다.
class Node {
  constructor(tag) {
    this.tag = tag;
    this.children = [];
    this.attributes = {};
    this.style = {};
    this.className = '';
  }
  append(...nodes) {
    this.children.push(...nodes);
  }
  get lastElementChild() {
    return this.children.findLast((child) => typeof child !== 'string') ?? null;
  }
  setAttribute(name, value) {
    this.attributes[name] = value;
  }
  set textContent(text) {
    this.children = [text];
  }
  set innerHTML(_) {
    throw new Error('innerHTML');
  }
}
globalThis.document = {
  createElement: (tag) => new Node(tag),
  createDocumentFragment: () => new Node('#'),
};

const { renderMarkdown } = await import('../src/ai-markdown.ts');
const { nextFollow } = await import('../src/ai-follow.ts');

/** 태그와 글을 한 줄로. 글자 노드는 따옴표로 싼다. */
const show = (node) =>
  typeof node === 'string'
    ? JSON.stringify(node)
    : `${node.tag}(${node.children.map(show).join(',')})`;
const render = (text) => renderMarkdown(text).children.map(show).join('');
const all = (node, tag) =>
  typeof node === 'string' ? [] : [...(node.tag === tag ? [node] : []), ...node.children.flatMap((c) => all(c, tag))];

test('파이프 표: 제목·본문·정렬·굵게', () => {
  const out = renderMarkdown('| 항목 | 배점 |\n|---|---:|\n| **기술** | 80 |\n| 가격 | 20 |\n뒤 글');
  assert.equal(
    out.children.map(show).join(''),
    'div(table(thead(tr(th("항목"),th("배점"))),tbody(tr(td(strong("기술")),td("80")),tr(td("가격"),td("20")))))p("뒤 글")',
  );
  assert.equal(out.children[0].className, 'ai-table');
  assert.equal(all(out, 'td')[1].style.textAlign, 'right');
});

test('표: 바깥 | 없음, 이스케이프, 모자라거나 남는 칸', () => {
  assert.equal(
    render('a | b\n:-: | -\nx\\|y\n1 | 2 | 3'),
    'div(table(thead(tr(th("a"),th("b"))),tbody(tr(td("x|y"),td()),tr(td("1"),td("2")))))',
  );
});

test('구분 줄이 없거나 코드 울타리 안이면 표가 아니다', () => {
  assert.equal(render('| a | b |'), 'p("| a | b |")');
  assert.equal(render('a | b\n---'), 'p("a | b",br(),"---")');
  assert.equal(render('```\n|a|\n|-|\n```'), 'pre(code("|a|\\n|-|"))');
});

test('제목·목록·굵게·코드', () => {
  assert.equal(
    render('## 요약\n- `a` 하나\n- **둘**\n\n3. 셋'),
    'h4("요약")ul(li(code("a")," 하나"),li(strong("둘")))ol(li("셋"))',
  );
});

test('중첩 목록은 들여쓰기대로 겹친다', () => {
  assert.equal(
    render('1. 하나\n   - 가\n   - 나\n     - 다\n2. 둘\n\n   - 라\n3. 셋'),
    'ol(li("하나",ul(li("가"),li("나",ul(li("다"))))),li("둘",ul(li("라"))),li("셋"))',
  );
  assert.equal(render('- a\n  설명\n  - b\n뒤 글\n  - c'), 'ul(li("a",br(),"설명",ul(li("b"))))p("뒤 글")ul(li("c"))');
  assert.equal(render('- a\n - b\n1. c'), 'ul(li("a"),li("b"))ol(li("c"))');
});

test('HTML과 링크는 글자 그대로다', () => {
  const attack = '<img src=x onerror=alert(1)>';
  const link = '[x](javascript:alert(1))';
  const out = renderMarkdown(`# ${attack}\n| ${attack} |\n|---|\n| <script>x</script> |\n- ${link}\n\`${attack}\``);
  const tags = new Set();
  const walk = (node) => {
    if (typeof node === 'string') return;
    tags.add(node.tag);
    assert.deepEqual(Object.keys(node.attributes), []);
    node.children.forEach(walk);
  };
  walk(out);
  assert.deepEqual([...tags].sort(), ['#', 'code', 'div', 'h4', 'li', 'p', 'table', 'tbody', 'td', 'th', 'thead', 'tr', 'ul']);
  assert.ok(show(out).includes(JSON.stringify(attack)));
  assert.ok(show(out).includes(JSON.stringify(link)));
});

const box = (scrollTop) => ({ scrollTop, scrollHeight: 1000, clientHeight: 400 });

test('스크롤: 위로 올리면 멈추고, 바닥에 오면 다시 따라간다', () => {
  assert.equal(nextFollow(true, 600, box(300)), false);
  assert.equal(nextFollow(false, 300, box(350)), false);
  assert.equal(nextFollow(false, 350, box(540)), true);
});

test('스크롤: 글이 늘어 바닥이 멀어진 것만으로는 멈추지 않는다', () => {
  assert.equal(nextFollow(true, 100, box(100)), true);
  assert.equal(nextFollow(true, 100, box(200)), true);
});
