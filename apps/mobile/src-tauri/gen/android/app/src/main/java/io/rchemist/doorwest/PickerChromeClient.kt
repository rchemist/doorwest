package io.rchemist.doorwest

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.util.Log
import android.view.View
import android.webkit.ConsoleMessage
import android.webkit.GeolocationPermissions
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebView

// 사진 한 장을 고르는 입력 칸(accept="image/*", 촬영 아님)은 전체 화면 사진 선택기를 연다.
// wry의 기본 길(ACTION_GET_CONTENT)은 Android 14+에서 선택기를 아래쪽 반쪽 시트로 띄운다. 시트
// 위 어두운 쪽을 누르면 취소와 같은데 알림이 없어 "눌렀는데 사진이 들어오지 않는다"로 보인다.
// 나머지 콜백은 모두 wry가 세운 클라이언트(RustWebChromeClient)에게 그대로 넘긴다.
class PickerChromeClient(private val activity: WryActivity, private val base: WebChromeClient) : WebChromeClient() {
  override fun onShowFileChooser(
    webView: WebView,
    filePathCallback: ValueCallback<Array<Uri?>?>,
    fileChooserParams: FileChooserParams
  ): Boolean {
    val types = fileChooserParams.acceptTypes.filter { it.isNotBlank() }
    val single = fileChooserParams.mode == FileChooserParams.MODE_OPEN
    val oneImage = single && !fileChooserParams.isCaptureEnabled && types.isNotEmpty() && types.all { it == "image/*" }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && oneImage) {
      try {
        activity.launchActivityForResult(Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*")) { result ->
          // wry의 showFilePicker와 같은 모양이다: 고른 것은 주소 하나, 취소·실패는 null 한 번.
          val uri: Uri? = if (result?.resultCode == Activity.RESULT_OK) result.data?.data else null
          Log.i("S0", "photo picker ${if (uri != null) "picked" else "cancelled"}")
          filePathCallback.onReceiveValue(uri?.let { arrayOf(it) })
        }
        return true
      } catch (e: ActivityNotFoundException) {
        Log.w("S0", "photo picker unavailable: ${e.message}")
      }
    }
    return base.onShowFileChooser(webView, filePathCallback, fileChooserParams)
  }

  override fun onShowCustomView(view: View, callback: CustomViewCallback) = base.onShowCustomView(view, callback)
  override fun onHideCustomView() = base.onHideCustomView()
  override fun onPermissionRequest(request: PermissionRequest) = base.onPermissionRequest(request)
  override fun getDefaultVideoPoster(): Bitmap? = base.defaultVideoPoster
  override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) =
    base.onGeolocationPermissionsShowPrompt(origin, callback)
  override fun onJsAlert(view: WebView, url: String, message: String, result: JsResult): Boolean =
    base.onJsAlert(view, url, message, result)
  override fun onJsConfirm(view: WebView, url: String, message: String, result: JsResult): Boolean =
    base.onJsConfirm(view, url, message, result)
  override fun onJsPrompt(view: WebView, url: String, message: String, defaultValue: String, result: JsPromptResult): Boolean =
    base.onJsPrompt(view, url, message, defaultValue, result)
  override fun onConsoleMessage(consoleMessage: ConsoleMessage): Boolean = base.onConsoleMessage(consoleMessage)
  override fun onReceivedTitle(view: WebView, title: String) = base.onReceivedTitle(view, title)
}
