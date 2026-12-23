// 칸에 넣을 값의 모양(R3 다듬기): 내 정보에 숫자만 적어 둔 휴대전화·생년월일을 서류에 맞는 꼴로.
// 사용자가 이미 꼴을 갖춰 적었으면(하이픈·점·글자 포함) 그대로 둔다.
import type { FieldKey } from './people-types.ts';

/** 숫자만인 휴대전화(01로 시작 10~11자리)는 3-3-4 / 3-4-4로, 숫자만인 생년월일 8자리는 날짜 꼴로. */
export function formatFieldValue(key: FieldKey, raw: string, locale: string): string {
  const v = raw.trim();
  if (!/^\d+$/.test(v)) return v;
  if (key === 'phone' && /^01\d{8,9}$/.test(v)) {
    return v.length === 10 ? `${v.slice(0, 3)}-${v.slice(3, 6)}-${v.slice(6)}` : `${v.slice(0, 3)}-${v.slice(3, 7)}-${v.slice(7)}`;
  }
  if (key === 'birth' && v.length === 8) {
    const y = +v.slice(0, 4), m = +v.slice(4, 6), d = +v.slice(6, 8);
    const ok = y >= 1900 && y <= 2100 && m >= 1 && m <= 12 && d >= 1 && d <= new Date(Date.UTC(y, m, 0)).getUTCDate();
    if (!ok) return v;
    const mm = v.slice(4, 6), dd = v.slice(6, 8);
    return locale.startsWith('ko') ? `${y}. ${mm}. ${dd}.` : `${y}-${mm}-${dd}`;
  }
  return v;
}
