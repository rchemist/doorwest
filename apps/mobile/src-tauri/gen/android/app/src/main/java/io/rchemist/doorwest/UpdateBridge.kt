package io.rchemist.doorwest

import android.util.Log
import android.webkit.JavascriptInterface
import android.webkit.WebView
import com.google.android.play.core.appupdate.AppUpdateManager
import com.google.android.play.core.appupdate.AppUpdateManagerFactory
import com.google.android.play.core.appupdate.AppUpdateOptions
import com.google.android.play.core.appupdate.testing.FakeAppUpdateManager
import com.google.android.play.core.install.InstallStateUpdatedListener
import com.google.android.play.core.install.model.AppUpdateType
import com.google.android.play.core.install.model.InstallStatus
import com.google.android.play.core.install.model.UpdateAvailability
import java.io.File

// 웹 화면(store-update.ts)이 Google Play의 앱 내 업데이트를 부탁하는 다리. 받기와 설치는 Play가 한다.
// 결과는 window.__dwUpdate(상태)로 돌아온다: available · none · ready · failed.
// Play에서 받지 않은 앱은 확인이 실패하며 none으로 답한다. 디버그 빌드는 앱 외부 전용 폴더에
// fake-update 파일이 있을 때만 FakeAppUpdateManager로 흐름을 확인한다.
class UpdateBridge(private val activity: MainActivity, private val webView: WebView) {
  private val fake by lazy { BuildConfig.DEBUG && File(activity.getExternalFilesDir(null), "fake-update").exists() }
  private val manager: AppUpdateManager by lazy {
    if (fake) FakeAppUpdateManager(activity).apply { setUpdateAvailable(Int.MAX_VALUE, AppUpdateType.FLEXIBLE) }
    else AppUpdateManagerFactory.create(activity)
  }
  private var listening = false
  private val listener = InstallStateUpdatedListener { state ->
    when (state.installStatus()) {
      InstallStatus.DOWNLOADED -> tell("ready")
      InstallStatus.FAILED -> tell("failed")
      InstallStatus.CANCELED -> tell("none")
    }
  }

  private fun tell(state: String) {
    Log.i("S0", "update $state fake=$fake")
    webView.post { webView.evaluateJavascript("window.__dwUpdate&&window.__dwUpdate('$state')", null) }
  }

  /** 새 버전이 있는지, 지난번에 받아 두고 설치하지 않은 것이 있는지 본다. */
  @JavascriptInterface
  fun check() = activity.runOnUiThread {
    manager.appUpdateInfo
      .addOnSuccessListener { info ->
        tell(
          when {
            info.installStatus() == InstallStatus.DOWNLOADED -> "ready"
            info.updateAvailability() == UpdateAvailability.UPDATE_AVAILABLE && info.isUpdateTypeAllowed(AppUpdateType.FLEXIBLE) -> "available"
            else -> "none"
          }
        )
      }
      .addOnFailureListener { tell("none") }
  }

  /** Play의 확인 창을 띄우고, 받아들이면 앱을 쓰는 동안 뒤에서 받는다. */
  @JavascriptInterface
  fun start() = activity.runOnUiThread {
    if (!listening) {
      listening = true
      manager.registerListener(listener)
    }
    // 한 번 쓴 정보는 다시 쓸 수 없어 새로 묻는다.
    manager.appUpdateInfo
      .addOnSuccessListener { info ->
        if (activity.isFinishing || activity.isDestroyed) return@addOnSuccessListener
        manager.startUpdateFlow(info, activity, AppUpdateOptions.newBuilder(AppUpdateType.FLEXIBLE).build())
          .addOnSuccessListener { result ->
            if (result != android.app.Activity.RESULT_OK) tell("none")
            else if (fake) (manager as FakeAppUpdateManager).run { userAcceptsUpdate(); downloadStarts(); downloadCompletes() }
          }
          .addOnFailureListener { tell("failed") }
      }
      .addOnFailureListener { tell("failed") }
  }

  /** 받아 둔 것을 설치한다. Play가 앱을 다시 켠다. */
  @JavascriptInterface
  fun finish() = activity.runOnUiThread {
    manager.completeUpdate().addOnFailureListener { tell("failed") }
  }

  fun release() {
    if (listening) manager.unregisterListener(listener)
    listening = false
  }
}
