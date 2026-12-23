// 보내기 전 점검: HWP·HWPX의 글자에서 개인정보 번호를 찾고, 번호 뒷자리를 가린 사본 바이트를 만든다.
// 화면에 열린 문서는 건드리지 않는다: 같은 바이트를 별도 문서로 열어 바꾼 뒤 내보낸다. 번호 원문은 로그·화면에 남기지 않는다.
import type { HwpDocument } from '@rhwp/core';
import { findPii, maskPii, PII_LABEL, type PiiFinding, type PiiKind } from './pii-find.ts';
import { getLocale, t } from './i18n.ts';

type Open = new (bytes: Uint8Array) => HwpDocument;

const unescapeXml = (s: string) => s
  .replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&apos;/g, "'")
  .replace(/&#x([0-9a-f]+);/gi, (_, h) => String.fromCodePoint(parseInt(h, 16)))
  .replace(/&#(\d+);/g, (_, d) => String.fromCodePoint(Number(d)))
  .replace(/&amp;/g, '&');

const attr = (attrs: string, name: string): number | null => {
  const m = new RegExp(`\\s${name}="([-\\d.]+)"`).exec(attrs);
  return m ? Number(m[1]) : null;
};

/**
 * 한 쪽의 글자(쪽 SVG의 글자를 이어 붙인 것). 글자 조각은 자리를 따라 잇는다: 줄(y)이 바뀌면 줄바꿈,
 * 같은 줄에서 글자 폭의 1.5배 넘게 벌어지면(표의 옆 칸 등) 띄어쓰기. 구분 없이 이으면 문단 끝의 번호가
 * 다음 줄 숫자와 붙어 번호 찾기가 놓친다.
 */
export function svgPageText(svg: string): string {
  let out = '';
  let prev: { x: number; y: number; size: number } | null = null;
  for (const m of svg.matchAll(/<text\b([^>]*)>([^<>]+)<\/text>/g)) {
    const text = unescapeXml(m[2]);
    const x = attr(m[1], 'x');
    const y = attr(m[1], 'y');
    const size = attr(m[1], 'font-size') ?? 16;
    if (prev && x !== null && y !== null) {
      if (Math.abs(y - prev.y) > prev.size * 0.3 || x < prev.x) out += '\n';
      else if (x - prev.x > Math.max(size, prev.size) * 1.5) out += ' ';
    }
    out += text;
    prev = x !== null && y !== null ? { x, y, size } : null;
  }
  return out;
}

export function hwpPageText(d: HwpDocument, i: number): string {
  return svgPageText(d.renderPageSvg(i));
}

/** 문서 글자 전체(쪽 SVG의 글자를 이어 붙인 것). 쪽 사이는 줄바꿈. */
export function hwpPlainText(d: HwpDocument): string {
  const pages: string[] = [];
  for (let i = 0; i < d.pageCount(); i++) pages.push(hwpPageText(d, i));
  return pages.join('\n');
}

export type PiiSummary = { total: number; byKind: Partial<Record<PiiKind, number>>; findings: PiiFinding[] };

export function summarize(findings: PiiFinding[]): PiiSummary {
  const byKind: Partial<Record<PiiKind, number>> = {};
  for (const f of findings) byKind[f.kind] = (byKind[f.kind] ?? 0) + 1;
  return { total: findings.length, byKind, findings };
}

/** 시트에 쓸 한 줄: "주민등록번호 1곳, 계좌번호 1곳이 있어요". 번호 원문은 넣지 않는다. */
export function summaryLine(s: PiiSummary): string {
  const kinds = Object.keys(s.byKind) as PiiKind[];
  if (getLocale() !== 'ko') {
    const parts = kinds.map((k) => t("{label} ×{n}", { label: PII_LABEL[k], n: s.byKind[k] ?? 0 }));
    return t("{list} 찾음", { list: parts.join(', ') });
  }
  const parts = kinds.map((k) => `${PII_LABEL[k]} ${s.byKind[k]}곳`);
  return `${parts.join(', ')}이 있어요`;
}

/** 열린 HWP·HWPX 문서에서 개인정보를 찾는다. */
export function findInHwp(d: HwpDocument): PiiSummary {
  return summarize(findPii(hwpPlainText(d)));
}

/**
 * 바이트를 별도 문서로 열어 찾은 번호를 가린 모양으로 바꾼 사본을 돌려준다. 바꾼 사본을 다시 찾아 남은 번호가 있으면 null.
 * 화면 문서·작업 사본은 건드리지 않는다.
 */
export function maskedHwpBytes(bytes: Uint8Array, kind: 'HWP' | 'HWPX', Doc: Open): Uint8Array | null {
  const d = new Doc(bytes);
  try {
    const found = findPii(hwpPlainText(d));
    const seen = new Set<string>();
    for (const f of found) {
      if (seen.has(f.text)) continue;
      seen.add(f.text);
      d.replaceAll(f.text, maskPii(f), false);
    }
    // 미리보기 그림은 예전 판 첫 쪽을 그린 것이라 가리기 전 번호가 보일 수 있다.
    // 글자 미리보기는 저장할 때 본문에서 다시 만들지만 그림은 다시 그릴 수 없어 비운다.
    d.clearPreviewImage();
    const out = kind === 'HWPX' ? d.exportHwpx() : d.exportHwp();
    // 다시 열어 남은 번호가 없는지 본다
    const check = new Doc(out);
    try { if (findPii(hwpPlainText(check)).length) return null; } finally { check.free(); }
    return out;
  } finally { d.free(); }
}
