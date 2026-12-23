// 제출 기한을 OS 캘린더의 새 일정 화면으로 넘긴다. 일정은 사용자가 그 화면에서 직접 저장한다.
// Android: MainActivity가 "DoorWestCalendar"로 붙인 다리(CalendarBridge.kt, Intent.ACTION_INSERT, 권한 없음).
// iOS: Rust 명령 calendar_add가 EventKitUI 새 일정 화면을 띄운다(src-tauri/src/ios_calendar.rs, iOS 17+).
// 그 밖(데스크톱·개발 브라우저·iOS 16 이하·캘린더 앱 없음)은 .ics 파일을 공유로 대신한다. 그것도 안 되면 토스트.
import { invoke } from '@tauri-apps/api/core';
import { shareBytes } from './docs.ts';
import { shareFile } from './share.ts';
import { EVENT_NOTE, eventTitle, icsName, icsOf } from './calendar-ics.ts';
import { t } from './i18n.ts';

type DoorWestCalendar = { insert(title: string, year: number, month: number, day: number, note: string): boolean };
const androidBridge = (): DoorWestCalendar | undefined => (window as unknown as { DoorWestCalendar?: DoorWestCalendar }).DoorWestCalendar;

/** .ics 파일을 공유로 보낸다(받은 앱이 캘린더로 열어 준다). 공유가 안 되면 false. */
async function shareIcs(title: string, iso: string): Promise<boolean> {
  try {
    const bytes = new TextEncoder().encode(icsOf(title, iso, EVENT_NOTE));
    const name = icsName(title);
    const path = await shareBytes(name, bytes);
    return await shareFile(path, name);
  } catch {
    return false;
  }
}

/**
 * 기한(iso "YYYY-MM-DD")을 캘린더 새 일정 화면으로 넘긴다. docName은 문서 이름(확장자 포함 가능).
 * 저장 여부는 사용자가 OS 화면에서 정하므로 앱은 일정이 들어갔는지 알 수 없다(iOS만 저장했는지 알려 준다).
 */
export async function addDeadlineToCalendar(docName: string, iso: string, toast: (msg: string) => void): Promise<void> {
  const title = eventTitle(docName);
  const [y, m, d] = iso.split('-').map(Number);
  const bridge = androidBridge();
  if (bridge) {
    // 캘린더 앱이 없어 열지 못하면 다리가 __dwCalendarFail을 부른다 → .ics로 대신한다.
    const w = window as unknown as { __dwCalendarFail?: () => void };
    w.__dwCalendarFail = () => { delete w.__dwCalendarFail; void shareIcs(title, iso).then((ok) => { if (!ok) toast(t("이 기기에서는 캘린더에 넣을 수 없어요")); }); };
    let ok = false;
    try { ok = bridge.insert(title, y, m, d, EVENT_NOTE) === true; } catch { ok = false; }
    if (ok) return;
    delete w.__dwCalendarFail;
  } else {
    try {
      const r = await invoke<{ supported: boolean; saved: boolean } | null>('calendar_add', { title, date: iso, note: EVENT_NOTE });
      if (r?.supported) {
        if (r.saved) toast(t("캘린더에 넣었어요"));
        return;
      }
    } catch { /* 명령이 없는 환경: 아래 대체로 */ }
  }
  if (!(await shareIcs(title, iso))) toast(t("이 기기에서는 캘린더에 넣을 수 없어요"));
}
