// 외부 HTML을 Office 문서에 붙이기 전에 흰 종이에서 안 보이게 될 색을 걷어 낸다.
//
// WebKit은 paste 사건의 text/html을 다시 직렬화하면서 문서 기본 글자색을 인라인한다. 다크 화면
// 에서는 색 지정이 없던 글도 color: rgb(255,255,255)가 되고 LibreOffice는 그대로 흰 글자로 읽는다.
// 어두운 표 칸 밖에서는 밝은 무채색 글자색과 어두운 배경을 지우고, 그 밖의 색은 그대로 둔다.
// caret-color는 LibreOffice가 글자색으로 읽으므로 어디서든 지운다.
// HWP 탭의 같은 규칙은 rhwp 포크 rhwp-studio/src/engine/office-html-colors.ts에 있다.

type Rgb = [number, number, number];

interface Level {
  name: string;
  darkCell: boolean;
  /** 이 요소나 바깥에서 지운 밝은 색. 어두운 칸이 물려받던 색이면 칸에 다시 적는다. */
  dropped: string | null;
}

const TAG = /<(\/?)([a-zA-Z][\w:-]*)((?:[^<>"']|"[^"]*"|'[^']*')*)>/g;
const STYLE = /(\sstyle\s*=\s*)("[^"]*"|'[^']*')/i;
const BGCOLOR = /\sbgcolor\s*=\s*["']?([^"'\s>]+)/i;
const VOID = new Set(['br', 'img', 'meta', 'hr', 'input', 'col', 'link', 'wbr']);
const CELLS = new Set(['table', 'tr', 'td', 'th']);

function parseColor(value: string): Rgb | null {
  const css = value.replace(/!important/i, '').trim().toLowerCase();
  if (css === 'white') return [255, 255, 255];
  if (css === 'black') return [0, 0, 0];
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})\b/.exec(css)?.[1];
  if (hex) {
    const full = hex.length === 3 ? [...hex].map((c) => c + c).join('') : hex;
    return [0, 2, 4].map((i) => parseInt(full.slice(i, i + 2), 16)) as Rgb;
  }
  const parts = /rgba?\(([^)]*)\)/.exec(css)?.[1].split(/[\s,/]+/).filter(Boolean).map(Number);
  if (!parts || parts.length < 3 || parts.some(Number.isNaN) || parts[3] === 0) return null;
  return [parts[0], parts[1], parts[2]];
}

function luminance(rgb: Rgb): number {
  const [r, g, b] = rgb.map((v) => {
    const c = v / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** 흰 종이와의 대비가 1.75 에 못 미치는 무채색. 노랑 같은 유채색은 뜻 있는 색으로 본다. */
function fadesOnPaper(value: string): boolean {
  const rgb = parseColor(value);
  if (!rgb) return false;
  return Math.max(...rgb) - Math.min(...rgb) <= 48 && 1.05 / (luminance(rgb) + 0.05) < 1.75;
}

/** 검은 글자가 읽히지 않는 배경. */
function isDarkBackground(value: string): boolean {
  const rgb = parseColor(value);
  return !!rgb && (luminance(rgb) + 0.05) / 0.05 < 4.5;
}

/** `&quot;` 의 `;` 에서는 끊지 않고 style 을 선언 단위로 나눈다. */
function declarations(style: string): { property: string; value: string; raw: string }[] {
  return (style.match(/(?:&#?\w+;|[^;])+/g) ?? []).map((raw) => {
    const colon = raw.indexOf(':');
    return {
      property: raw.slice(0, Math.max(colon, 0)).trim().toLowerCase(),
      value: raw.slice(colon + 1).trim(),
      raw,
    };
  });
}

const isBackground = (property: string) => property === 'background-color' || property === 'background';

export function dropInvisibleColors(html: string): string {
  const stack: Level[] = [];

  return html.replace(TAG, (tag: string, slash: string, rawName: string, attrs: string) => {
    const name = rawName.toLowerCase();
    if (slash) {
      const open = stack.map((level) => level.name).lastIndexOf(name);
      if (open >= 0) stack.length = open;
      return tag;
    }

    const style = STYLE.exec(attrs);
    const decls = style ? declarations(style[2].slice(1, -1)) : [];
    const color = decls.filter((d) => d.property === 'color').pop()?.value ?? null;
    const parent = stack[stack.length - 1];
    const darkCell =
      !!parent?.darkCell ||
      (CELLS.has(name) &&
        (decls.some((d) => isBackground(d.property) && isDarkBackground(d.value)) ||
          isDarkBackground(BGCOLOR.exec(attrs)?.[1] ?? '')));

    let dropped = parent?.dropped ?? null;
    if (color !== null) dropped = !darkCell && fadesOnPaper(color) ? color : null;
    if (!VOID.has(name) && !attrs.trimEnd().endsWith('/')) stack.push({ name, darkCell, dropped });

    // LibreOffice는 caret-color를 글자색으로 읽는다. WebKit이 color와 같은 값으로 늘 함께 넣는다.
    let kept = decls.filter((d) => d.property !== 'caret-color');
    if (!darkCell) {
      kept = kept.filter(
        (d) =>
          !(d.property === 'color' && fadesOnPaper(d.value)) &&
          !(isBackground(d.property) && isDarkBackground(d.value)),
      );
    } else if (!parent?.darkCell && color === null && dropped) {
      kept = [...kept, { property: 'color', value: dropped, raw: `color: ${dropped.replace(/"/g, '')}` }];
    }

    let next = attrs;
    if (kept.length !== decls.length || kept.some((d, i) => d !== decls[i])) {
      const quote = style ? style[2][0] : '"';
      const body = kept.map((d) => d.raw.trim()).join('; ');
      next = style
        ? attrs.replace(STYLE, () => `${style[1]}${quote}${body}${quote}`)
        : `${attrs} style="${body}"`;
    }
    if (name === 'font' && !darkCell) {
      next = next.replace(/\scolor\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/i, (attr, value: string) =>
        fadesOnPaper(value.replace(/["']/g, '')) ? '' : attr,
      );
    }
    return next === attrs ? tag : `<${rawName}${next}>`;
  });
}
