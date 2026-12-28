import { formatOf } from './home-model.ts';

// 최근 문서 순서대로 모듈마다 한 번씩만 예열한다.
export function warmFormats(entries: string[]): string[] {
  const formats = new Set<string>();
  for (const entry of entries) {
    const format = formatOf(entry.slice(entry.lastIndexOf('.') + 1).toLowerCase());
    if (format === 'docx' || format === 'xlsx' || format === 'pptx') formats.add(format);
  }
  return [...formats];
}
