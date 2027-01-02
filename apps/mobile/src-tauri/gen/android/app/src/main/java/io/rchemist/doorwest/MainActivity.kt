package io.rchemist.doorwest

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Process
import android.os.SystemClock
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import java.io.File

// 공유·연결 프로그램으로 받은 문서를 앱 전용 폴더(files/incoming)에 복사한다.
// 메일 앱이 넘기는 content:// 주소는 대개 읽기 전용이고 잠깐만 유효하므로 바로 사본을 만든다.
// 웹 화면은 Rust 명령 import_incoming으로 이 사본을 문서 폴더(docs/<id>/)로 옮겨 연다.
class MainActivity : TauriActivity() {
  // 종이 스캔 다리: 액티비티 결과 등록이 STARTED 전이어야 하므로 필드로 둔다.
  private val scanBridge = ScanBridge(this)
  // 자체 촬영 다리(F11c): CAMERA 권한 결과 등록이 STARTED 전이어야 하므로 필드로 둔다.
  private val cameraBridge = CameraBridge(this)
  // 읽어 주기 다리: 앱이 뒤로 가면 읽기를 멈추고, 끝나면 음성 엔진을 놓는다.
  private var updateBridge: UpdateBridge? = null
  private var speechBridge: SpeechBridge? = null
  private var webViewRef: WebView? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    Log.i("S0", "mark process_start boot=${Process.getStartElapsedRealtime()}")
    Log.i("S0", "mark activity_create boot=${SystemClock.elapsedRealtime()}")
    if (savedInstanceState == null && !receive(intent) && BuildConfig.DEBUG) takeMeasureDrop()
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    fitAboveKeyboard()
  }

  // 화면 끝까지 그리기(edge-to-edge)에서는 키보드가 떠도 웹 화면이 줄지 않아, 아래에 붙은 내 정보 칩·입력 칸이 키보드에 가린다.
  // 키보드 높이만큼만 아래 여백을 준다. 상태·탐색 막대 여백은 웹 화면이 env()로 맡으므로 더하지 않는다.
  private fun fitAboveKeyboard() {
    val content = findViewById<android.view.View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
      v.setPadding(0, 0, 0, if (insets.isVisible(WindowInsetsCompat.Type.ime())) ime else 0)
      insets
    }
  }

  // singleTask라 앱이 떠 있을 때 온 공유·VIEW 인텐트는 여기로 온다. 사본을 만든 뒤 웹 화면에
  // iOS와 같은 "incoming" 이벤트를 보내 열려 있는 앱이 import_incoming으로 받게 한다.
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    receive(intent)
  }

  override fun onStop() {
    speechBridge?.stop()
    super.onStop()
  }

  override fun onDestroy() {
    cameraBridge.release()
    speechBridge?.shutdown()
    updateBridge?.release()
    super.onDestroy()
  }

  // 앱 안에서 밝기를 밝게·어둡게로 고르면 시스템 설정과 달라지므로, 상태·탐색 막대 글자색을 웹 화면이 정하게 한다.
  override fun onWebViewCreate(webView: WebView) {
    webViewRef = webView
    // 글자 크기(Q5): 웹뷰 자체 글자 배율(textZoom)은 100으로 고정해 화면 글자가 이중으로 커지지 않게 하고,
    // 시스템 글자 배수(fontScale)는 TextScaleBridge로 웹에 알려 앱 막대·시트만 --fs 배율로 키운다.
    webView.settings.textZoom = 100
    webView.addJavascriptInterface(TextScaleBridge(this), "DoorWestTextScale")
    webView.addJavascriptInterface(SystemBars(this), "DoorWestBars")
    webView.addJavascriptInterface(ShareBridge(this), "DoorWestShare")
    webView.addJavascriptInterface(PrintBridge(this, webView), "DoorWestPrint")
    webView.addJavascriptInterface(ReviewBridge(this), "DoorWestReview")
    updateBridge = UpdateBridge(this, webView).also { webView.addJavascriptInterface(it, "DoorWestUpdate") }
    webView.addJavascriptInterface(CalendarBridge(this, webView), "DoorWestCalendar")
    // AI 연결: 결과는 비동기라 window.__dwAi(id, 결과 JSON)로 돌아온다.
    webView.addJavascriptInterface(AiBridge(this, webView), "DoorWestAi")
    speechBridge = SpeechBridge(this, webView).also { webView.addJavascriptInterface(it, "DoorWestSpeech") }
    scanBridge.attach(webView)
    webView.addJavascriptInterface(scanBridge, "DoorWestScan")
    cameraBridge.attach(webView)
    webView.addJavascriptInterface(cameraBridge, "DoorWestCamera")
    routeBackToWeb(webView)
    installPhotoPicker(webView)
  }

  // 사진 한 장 고르기 입력 칸은 전체 화면 사진 선택기를 쓴다(PickerChromeClient). wry가 세운 크롬
  // 클라이언트를 감싸는 것이므로 wry가 세운 뒤(만들기 한 바퀴 뒤)에 끼운다.
  private fun installPhotoPicker(webView: WebView) {
    webView.post {
      val base = webView.webChromeClient ?: return@post
      if (base !is PickerChromeClient) webView.webChromeClient = PickerChromeClient(this, base)
    }
  }

  // 시스템 뒤로 가기: window.__dwBack()이 true면 웹 화면이 처리한 것(시트 닫기·고치기 마치기·홈으로 등).
  // false거나 답이 없으면(아직 안 뜸) 원래대로 앱을 닫는다.
  private fun routeBackToWeb(webView: WebView) {
    val callback = object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        webView.evaluateJavascript("(function(){try{return !!(window.__dwBack&&window.__dwBack())}catch(e){return false}})()") { r ->
          if (r != "true") {
            isEnabled = false
            onBackPressedDispatcher.onBackPressed()
            isEnabled = true
          }
        }
      }
    }
    onBackPressedDispatcher.addCallback(this, callback)
  }

  // S0 측정용: adb가 앱 외부 전용 폴더(Android/data/<앱>/files/s0-drop)에 넣은 문서를 받은 파일로 옮긴다.
  // 릴리스 빌드는 run-as를 쓸 수 없어서 이 경로로 측정 문서를 넣는다.
  private fun takeMeasureDrop() {
    val drop = getExternalFilesDir("s0-drop") ?: return
    val doc = drop.listFiles()?.filter { it.isFile }?.maxByOrNull { it.lastModified() } ?: return
    val dir = File(filesDir, "incoming")
    dir.deleteRecursively()
    dir.mkdirs()
    doc.copyTo(File(dir, doc.name), overwrite = true)
    doc.delete()
    Log.i("S0", "measure drop ${doc.name} bytes=${File(dir, doc.name).length()}")
  }

  // 복사는 UI 스레드 밖에서 한 줄로 이어서 한다(네트워크 공급자는 느릴 수 있다). 받는 동안은 ".part-" 이름으로
  // 쓰고 다 쓰면 이름을 바꾼다. Rust import_incoming은 ".part-" 파일을 보지 않으므로 반쪽 파일을 문서로 들이지 않는다.
  private val copier = java.util.concurrent.Executors.newSingleThreadExecutor { r -> Thread(r, "dw-incoming").apply { isDaemon = true } }

  // 받을 문서가 있는 인텐트면 true(복사는 뒤에서 이어진다). 끝나면 웹 화면에 "incoming"을 알린다.
  private fun receive(intent: Intent?): Boolean {
    val uri: Uri = when (intent?.action) {
      Intent.ACTION_VIEW -> intent.data
      Intent.ACTION_SEND ->
        if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        else @Suppress("DEPRECATION") intent.getParcelableExtra(Intent.EXTRA_STREAM)
      else -> null
    } ?: return false
    // 매니페스트 필터는 content만 받는다. 명시적 인텐트로 file:// 등을 넘겨 앱 비공개 파일을 끌어오지 못하게 한다.
    if (uri.scheme != "content") return false
    copier.execute {
      try {
        val t = SystemClock.elapsedRealtime()
        val dir = File(filesDir, "incoming")
        dir.deleteRecursively()
        dir.mkdirs()
        val name = safeName(displayName(uri))
        val part = File(dir, ".part-$name")
        val out = File(dir, name)
        contentResolver.openInputStream(uri)?.use { input -> part.outputStream().use { input.copyTo(it) } }
        if (part.exists() && !part.renameTo(out)) throw java.io.IOException("rename failed")
        Log.i("S0", "received ${out.name} bytes=${out.length()} copyMs=${SystemClock.elapsedRealtime() - t}")
        runOnUiThread {
          webViewRef?.evaluateJavascript(
            "try{window.__TAURI_INTERNALS__.invoke('plugin:event|emit',{event:'incoming'})}catch(e){}", null
          )
        }
      } catch (e: Exception) {
        Log.e("S0", "receive failed: $e")
        // 복사 도중 끊기면 잘린 파일이 문서로 들어가지 않게 비운다.
        File(filesDir, "incoming").deleteRecursively()
      }
    }
    return true
  }

  private fun displayName(uri: Uri): String {
    contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
      if (c.moveToFirst()) c.getString(0)?.let { return it }
    }
    return uri.lastPathSegment ?: "document.hwp"
  }

  private fun safeName(name: String): String =
    name.substringAfterLast('/').replace(Regex("[\\\\:*?\"<>|]"), "_").ifBlank { "document.hwp" }
}

class SystemBars(private val activity: MainActivity) {
  @JavascriptInterface
  fun setDark(dark: Boolean) {
    activity.runOnUiThread {
      val c = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
      c.isAppearanceLightStatusBars = !dark
      c.isAppearanceLightNavigationBars = !dark
    }
  }
}

// 글자 크기 다리(접근성 Q5 Larger Text): 시스템 글자 배수(fontScale)를 웹 화면에 알린다.
// 웹 화면(text-scale.ts)은 이 배수를 --fs로 받아 앱 막대·시트만 키우고, 문서는 그대로 둔다.
class TextScaleBridge(private val activity: MainActivity) {
  @JavascriptInterface
  fun scale(): Double = activity.resources.configuration.fontScale.toDouble()
}
