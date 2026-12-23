// 문제 알리기 메일. DOM·Tauri를 모르는 순수 모듈이라 Node에서 바로 시험한다
// (fixtures/report.test.mjs). 문서 내용·파일 이름은 여기로 들어오지도, 나가지도 않는다.
// 문서에 관해서는 형식(HWP 따위)과 쪽 수뿐이다.
import { t } from './i18n.ts';

export type ReportDoc = { kind: string; pages: number } | null; // kind like 'HWP','HWPX','PDF','DOCX'; null on home screen

export const REPORT_MAIL_TO = 'service@rchemist.io';

export type ReportMailInput = {
  symptom: string;
  note: string;
  version: string;
  os: string;
  device: string;
  doc: ReportDoc;
};

// 메일 본문 규격: 증상·설명, 빈 줄, 앱·기기 정보, 빈 줄, 문서 미포함 안내.
// symptom에는 한국어 원문 키가 들어오고, en 로케일에서는 여기서 영어로 바꾼다.
export function reportMailBody(input: ReportMailInput): string {
  const note = input.note.trim();
  return [
    t("증상: {symptom}", { symptom: t(input.symptom) }),
    t("설명: {note}", { note: note || t("(없음)") }),
    '',
    t("앱 버전: {v}", { v: input.version }),
    `OS: ${input.os}`,
    t("기기: {d}", { d: input.device }),
    t("문서 형식: {kind}", { kind: input.doc ? input.doc.kind : t("(문서 없음)") }),
    t("쪽 수: {n}", { n: input.doc ? String(input.doc.pages) : '-' }),
    '',
    t("문서 내용은 포함되지 않았어요."),
  ].join('\n');
}

/** Pure: the mailto URL for the given answers (exported for testing). */
export function reportMailto(input: ReportMailInput): string {
  // mailto 규격은 줄바꿈을 CRLF(%0D%0A)로 요구한다. encodeURIComponent는 %0A만 내므로 바꿔 준다.
  const enc = (s: string) => encodeURIComponent(s).replace(/%0A/g, '%0D%0A');
  const subject = t("[도어웨스트] 문제 알리기 - {symptom}", { symptom: t(input.symptom) });
  return `mailto:${REPORT_MAIL_TO}?subject=${enc(subject)}&body=${enc(reportMailBody(input))}`;
}

// ── UA 읽기 ────────────────────────────────────────────────
// 기기·OS는 UA 문자열에서만 얻는다. 그 밖의 것(문서·파일 이름 따위)은 아무것도 보지 않는다.
// Tauri WebView의 UA는 플랫폼 WebKit·WebView의 그것과 같다.

// 예: 'Android 15', 'iOS 18.0', 'macOS 15.1', 'Windows', '알 수 없음'.
// iOS UA는 "like Mac OS X"를 담고 있으므로 맥보다 먼저 본다. iOS 버전의 _는 점으로.
export function osFromUA(ua: string): string {
  const android = /Android (\d+(?:\.\d+)?)/.exec(ua);
  if (android) return `Android ${android[1]}`;
  const ios = /(?:iPhone|iPad|iPod)[^)]*?OS (\d+(?:_\d+)*)/.exec(ua) ?? /CPU OS (\d+(?:_\d+)*)/.exec(ua);
  if (ios) return `iOS ${ios[1].replace(/_/g, '.')}`;
  const mac = /Mac OS X (\d+(?:_\d+)*)/.exec(ua);
  if (mac) return `macOS ${mac[1].replace(/_/g, '.')}`;
  if (/Windows NT/.test(ua)) return 'Windows';
  return t("알 수 없음");
}

// 예: 'iPhone', 'iPad', 'SM-S928N'(안드로이드 모델), 'Pixel 8', '알 수 없음'.
export function deviceFromUA(ua: string): string {
  if (/iPad/.test(ua)) return 'iPad';
  if (/iPhone/.test(ua)) return 'iPhone';
  if (/iPod/.test(ua)) return 'iPod';
  // "(Linux; Android 15; SM-S928N Build/AP3A.240905.015)"의 모델 부분. Build이 없는 기기도 있다.
  const m = /Android [\d.]+;\s*([^)]+)\)/.exec(ua);
  if (m) {
    const model = m[1].split(/\s+Build\//)[0].trim();
    if (model) return model;
  }
  return t("알 수 없음");
}
