// 다른 이름으로 저장·내보내기에서 고를 수 있는 형식, 파일 이름, 바꾸며 빠지는 것.
// 화면 문구는 여기서 옮기지 않고 한국어 원문 키만 돌려준다(부르는 쪽이 t()).

export type ExportFormat =
  | 'hwpx'
  | 'hwp'
  | 'docx'
  | 'odt'
  | 'xlsx'
  | 'ods'
  | 'pptx'
  | 'odp'
  | 'pdf'
  | 'png'
  | 'txt'
  | 'html'
  | 'csv';

export type Family = 'hwp' | 'text' | 'sheet' | 'slides';

const FAMILIES: Record<string, Family> = {
  hwp: 'hwp',
  hwpx: 'hwp',
  docx: 'text',
  odt: 'text',
  xlsx: 'sheet',
  ods: 'sheet',
  pptx: 'slides',
  odp: 'slides',
  doc: 'text',
  xls: 'sheet',
  ppt: 'slides',
};

/**
 * 옛 Office 형식과 그것을 이어 고치고 저장하는 형식. 옛 형식으로는 쓰지 않는다: 저장은 늘 새 파일이고
 * 원본은 그대로 남는다(store.rs도 옛 형식 자리의 쓰기를 거절한다).
 */
const MODERN: Record<string, 'docx' | 'xlsx' | 'pptx'> = { doc: 'docx', xls: 'xlsx', ppt: 'pptx' };

export const modernOf = (kind: string): 'docx' | 'xlsx' | 'pptx' | null => MODERN[kind] ?? null;

/**
 * 계열을 건너는 바꾸기(crates/dw-convert). 편집기가 달라지므로 다른 이름으로 저장은 새 탭에 연다.
 * 빠지는 것은 변환 결과의 보고를 그대로 알린다(convert-losses.ts).
 */
const CROSS: Record<string, ExportFormat> = { hwp: 'docx', hwpx: 'docx', docx: 'hwpx', doc: 'hwpx' };

export const isCross = (kind: string, format: string): boolean => CROSS[kind] === format;

/** 암호를 걸 수 있는 형식. 암호 문서를 그 밖의 형식으로 쓰면 암호 없는 파일이 된다. */
export const keepsPassword = (format: ExportFormat): boolean => format === 'hwp' || format === 'hwpx';

/** 다른 이름으로 저장할 수 있는 형식: 다시 열어 계속 고칠 수 있는 것만. */
const EDITABLE: Record<Family, ExportFormat[]> = {
  hwp: ['hwpx', 'hwp'],
  text: ['docx', 'odt'],
  sheet: ['xlsx', 'ods'],
  slides: ['pptx', 'odp'],
};

/** 내보내기에서만 고르는 형식. */
const EXPORTS: Record<Family, ExportFormat[]> = {
  hwp: ['pdf', 'png', 'txt', 'html'],
  text: ['pdf', 'png', 'txt', 'html'],
  sheet: ['pdf', 'png', 'csv', 'html'],
  slides: ['pdf', 'png'],
};

export const LABELS: Record<ExportFormat, string> = {
  hwpx: 'HWPX 문서',
  hwp: 'HWP 문서',
  docx: 'Word 문서 (DOCX)',
  odt: '오픈도큐먼트 글 (ODT)',
  xlsx: 'Excel 통합 문서 (XLSX)',
  ods: '오픈도큐먼트 시트 (ODS)',
  pptx: 'PowerPoint 프레젠테이션 (PPTX)',
  odp: '오픈도큐먼트 프레젠테이션 (ODP)',
  pdf: 'PDF',
  png: '쪽 그림 (PNG)',
  txt: '글자만 (TXT)',
  html: '웹 문서 (HTML)',
  csv: '값만 (CSV)',
};

export const familyOf = (kind: string): Family | null => FAMILIES[kind] ?? null;

export const saveAsFormats = (kind: string): ExportFormat[] => {
  const family = familyOf(kind);
  if (!family) return [];
  const cross = CROSS[kind];
  return cross ? [...EDITABLE[family], cross] : EDITABLE[family];
};

/** 내보낼 수 있는 형식: 같은 계열의 다른 편집 형식과 내보내기 전용 형식. */
export const exportFormats = (kind: string): ExportFormat[] => {
  const family = familyOf(kind);
  return family ? [...saveAsFormats(kind).filter((f) => f !== kind), ...EXPORTS[family]] : [];
};

export function extensionOf(path: string): string {
  const name = path.slice(Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1);
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : '';
}

/** `이름.확장자`에서 확장자만 바꾼다(확장자가 없으면 붙인다). */
export function withExtension(name: string, format: ExportFormat): string {
  const ext = extensionOf(name);
  return `${ext ? name.slice(0, -(ext.length + 1)) : name}.${format}`;
}

/**
 * 저장 창에서 고른 자리를 고른 형식의 파일 이름으로. 확장자가 다르면 덧붙이며, 그때는 창이
 * 덮어쓰기를 묻지 않은 자리라 `asked`가 null이다(다른 이름으로 저장·내보내기 공통).
 */
export function targetPath(picked: string, format: ExportFormat): { path: string; asked: string | null } {
  return extensionOf(picked) === format ? { path: picked, asked: picked } : { path: `${picked}.${format}`, asked: null };
}

/**
 * 쪽 그림 파일 경로들. 한 쪽이면 고른 경로 그대로, 여러 쪽이면 `이름-01.png`처럼 쪽 번호를
 * 자릿수를 맞춰 붙인다(파일 목록에서 쪽 차례대로 서게).
 */
export function pagePaths(path: string, pages: number): string[] {
  if (pages <= 1) return [path];
  const base = extensionOf(path) === 'png' ? path.slice(0, -4) : path;
  const width = String(pages).length;
  return Array.from({ length: pages }, (_, i) => `${base}-${String(i + 1).padStart(width, '0')}.png`);
}

/**
 * 바꾸면서 빠지거나 달라지는 것(한국어 원문 키). 비어 있으면 묻지 않고 쓴다.
 * HWP↔HWPX는 엔진이 알려 주는 항목(hwp-convert.ts)으로 판단하므로 여기에는 없다.
 */
export function lossNotes(kind: string, format: ExportFormat): string[] {
  const family = familyOf(kind);
  if (!family || format === kind || format === modernOf(kind) || format === 'pdf' || format === 'png' || isCross(kind, format)) return [];
  if (family === 'hwp') {
    if (format === 'txt') return ['글자만 남고 글자 모양·표의 선·그림은 빠집니다', '머리말·꼬리말·각주·글상자·수식도 빠집니다'];
    if (format === 'html') return ['쪽 나눔과 배치는 남지 않습니다', '머리말·꼬리말·각주·글상자·수식은 빠집니다'];
    return [];
  }
  if (format === 'txt') return ['글자만 남고 글자 모양·표의 선·그림은 빠집니다'];
  if (format === 'csv') return ['지금 보는 시트 하나의 값만 남습니다', '수식·서식·그림과 다른 시트는 빠집니다'];
  if (format === 'html') return ['쪽 나눔과 인쇄 설정은 남지 않습니다'];
  return ['일부 서식·배치·특수 기능은 다르게 보이거나 빠질 수 있습니다'];
}
