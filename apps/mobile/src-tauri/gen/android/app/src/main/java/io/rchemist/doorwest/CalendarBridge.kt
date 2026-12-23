package io.rchemist.doorwest

import android.content.Intent
import android.provider.CalendarContract
import android.util.Log
import android.webkit.JavascriptInterface
import android.webkit.WebView
import java.util.Calendar
import java.util.TimeZone

// 웹 화면이 제출 기한을 캘린더 앱의 새 일정 화면으로 넘기는 다리.
// Intent.ACTION_INSERT(CalendarContract.Events.CONTENT_URI)라 캘린더 권한이 필요 없다: 제목·종일 날짜·메모만 채워 두고
// 사용자가 캘린더 앱에서 저장한다. 앱은 일정을 읽지 않는다. 캘린더 앱이 없어 열 수 없으면 window.__dwCalendarFail()로 알린다.
class CalendarBridge(private val activity: MainActivity, private val webView: WebView) {
  // 종일 일정의 시작·끝은 기기 시간대의 그 날 자정이다(끝은 다음 날 자정). 캘린더 앱(Etar 등)은 넘긴 시각을
  // 현지 시각으로 읽어 자정일 때만 끝 날짜를 하루 당겨 보여 준다. UTC 자정을 넘기면 한국에서는 이틀짜리 일정이 되고
  // UTC보다 서쪽 시간대에서는 시작 날짜가 하루 앞당겨진다.
  @JavascriptInterface
  fun insert(title: String, year: Int, month: Int, day: Int, note: String): Boolean {
    if (month !in 1..12 || day !in 1..31 || year !in 1900..2200) return false
    val start = Calendar.getInstance(TimeZone.getDefault()).apply {
      clear()
      set(year, month - 1, day, 0, 0, 0)
    }
    val begin = start.timeInMillis
    // 서머타임 바뀌는 날에도 다음 날 자정이 되도록 24시간을 더하지 않고 날짜를 하나 올린다.
    val end = (start.clone() as Calendar).apply { add(Calendar.DAY_OF_MONTH, 1) }.timeInMillis
    val intent = Intent(Intent.ACTION_INSERT).apply {
      data = CalendarContract.Events.CONTENT_URI
      putExtra(CalendarContract.Events.TITLE, title)
      putExtra(CalendarContract.Events.DESCRIPTION, note)
      putExtra(CalendarContract.EXTRA_EVENT_ALL_DAY, true)
      putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, begin)
      putExtra(CalendarContract.EXTRA_EVENT_END_TIME, end)
    }
    // startActivity는 UI 스레드에서만 할 수 있다. 열지 못하면 웹 화면에 알려 .ics 공유로 대신하게 한다.
    activity.runOnUiThread {
      try {
        activity.startActivity(intent)
        Log.i("S0", "calendar insert $year-$month-$day")
      } catch (e: Exception) {
        Log.e("S0", "calendar insert failed: $e")
        webView.evaluateJavascript("window.__dwCalendarFail&&window.__dwCalendarFail()", null)
      }
    }
    return true
  }
}
