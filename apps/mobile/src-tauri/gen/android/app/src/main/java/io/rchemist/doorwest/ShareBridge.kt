package io.rchemist.doorwest

import android.content.ClipData
import android.content.Intent
import android.util.Log
import android.webkit.JavascriptInterface
import androidx.core.content.FileProvider
import java.io.File

// 웹 화면이 작업 사본(files/out)을 다른 앱(카카오톡·메일 등)으로 보내는 다리.
// Rust save_doc이 쓴 파일을 FileProvider의 content:// 주소로 감싸
// ACTION_SEND 시스템 공유 시트를 띄운다. 공유 화면은 OS가 그린다.
class ShareBridge(private val activity: MainActivity) {
  @JavascriptInterface
  fun shareFile(path: String, mime: String, title: String): Boolean {
    // 앱 전용 폴더(filesDir) 안의 파일만 내보낸다. canonical로 맞춰야
    // /data/data와 /data/user/0 심볼릭 링크 차이가 생기지 않는다.
    val file = runCatching { File(path).canonicalFile }.getOrNull() ?: return false
    val root = activity.filesDir.canonicalFile
    if (!file.path.startsWith(root.path + File.separator) || !file.isFile) return false
    val uri = FileProvider.getUriForFile(activity, activity.packageName + ".fileprovider", file)
    val send = Intent(Intent.ACTION_SEND).apply {
      type = shareType(mime)
      putExtra(Intent.EXTRA_STREAM, uri)
      // 첨부를 클립으로도 넣는다. 공유 화면이 고른 앱까지 읽기 권한이 전달된다.
      clipData = ClipData.newRawUri(title.ifBlank { file.name }, uri)
      addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    // startActivity는 UI 스레드에서만 할 수 있다. 요청을 받아 들였는지는 곧바로 알려 준다.
    activity.runOnUiThread {
      try {
        val chooser = Intent.createChooser(send, title.ifBlank { file.name }).apply {
          // 공유 대상 목록에서 도어웨스트 자신은 뺀다.
          putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, arrayOf(android.content.ComponentName(activity, MainActivity::class.java)))
        }
        activity.startActivity(chooser)
        Log.i("S0", "share ${file.name} mime=${send.type}")
      } catch (e: Exception) {
        Log.e("S0", "share failed: $e")
      }
    }
    return true
  }

  // 보낼 형식(MIME)을 정한다. 시스템 공유 창은 이 형식을 받는 앱이 하나뿐이면 묻지 않고 그 앱을 바로
  // 연다. HWPX(application/hwp+zip)는 깨끗한 기기에서 퀵 공유 하나만 걸려 공유 창을 건너뛴다.
  // 이 앱을 뺀 대상이 둘 미만이면 더 넓은 형식으로 바꿔 공유 창이 뜨게 한다. 대상이 여럿인 기기
  // (메신저·메일이 있는 평범한 폰)에서는 처음 형식을 그대로 쓴다.
  private fun shareType(mime: String): String {
    val want = mime.ifBlank { "application/octet-stream" }
    val self = android.content.ComponentName(activity, MainActivity::class.java)
    fun others(type: String): Int = activity.packageManager
      .queryIntentActivities(Intent(Intent.ACTION_SEND).setType(type), 0)
      .count { android.content.ComponentName(it.activityInfo.packageName, it.activityInfo.name) != self }
    if (others(want) >= 2) return want
    for (wide in listOf("application/zip", "application/octet-stream", "*/*")) {
      if (wide != want && others(wide) >= 2) {
        Log.i("S0", "share mime $want -> $wide (targets<2)")
        return wide
      }
    }
    return want
  }

  // 글 자체를 text/plain으로 보낸다(AI에게 넘기기). ChatGPT·Claude·Gemini 같은 앱은 공유된 글은
  // 받지만 .txt 파일(octet-stream)은 받지 않아 목록에 나오지 않는다.
  @JavascriptInterface
  fun shareText(text: String, title: String): Boolean {
    if (text.isBlank()) return false
    val send = Intent(Intent.ACTION_SEND).apply {
      type = "text/plain"
      putExtra(Intent.EXTRA_TEXT, text)
      if (title.isNotBlank()) putExtra(Intent.EXTRA_SUBJECT, title)
    }
    activity.runOnUiThread {
      try {
        val chooser = Intent.createChooser(send, title.ifBlank { null }).apply {
          putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, arrayOf(android.content.ComponentName(activity, MainActivity::class.java)))
        }
        activity.startActivity(chooser)
        Log.i("S0", "share text chars=${text.length}")
      } catch (e: Exception) {
        Log.e("S0", "share text failed: $e")
      }
    }
    return true
  }
}
