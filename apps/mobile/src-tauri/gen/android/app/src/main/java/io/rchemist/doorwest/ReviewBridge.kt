package io.rchemist.doorwest

import android.util.Log
import android.webkit.JavascriptInterface
import com.google.android.play.core.review.ReviewManager
import com.google.android.play.core.review.ReviewManagerFactory
import com.google.android.play.core.review.testing.FakeReviewManager

// 웹 화면(review.ts)이 스토어 별점 창을 부탁하는 다리. Google Play 인앱 리뷰 API를 쓴다.
// 별점 창은 Play가 그리며, 띄울지 말지도 Play가 정한다(횟수 제한). Play에서 받지 않은 앱
// (디버그·직접 설치)에서는 아무 창 없이 성공으로 끝나므로 오류를 따로 알리지 않는다.
// 디버그 빌드는 FakeReviewManager로 흐름(요청 → 띄우기 → 완료)만 확인한다. 창은 뜨지 않는다.
class ReviewBridge(private val activity: MainActivity) {
  private val manager: ReviewManager by lazy {
    if (BuildConfig.DEBUG) FakeReviewManager(activity) else ReviewManagerFactory.create(activity)
  }

  /** 요청을 받아들였으면 true. 결과는 기다리지 않는다(창이 떴는지 앱은 알 수 없다). */
  @JavascriptInterface
  fun request(): Boolean {
    activity.runOnUiThread {
      try {
        manager.requestReviewFlow().addOnCompleteListener { req ->
          if (!req.isSuccessful) {
            Log.i("S0", "review request failed: ${req.exception}")
            return@addOnCompleteListener
          }
          if (activity.isFinishing || activity.isDestroyed) return@addOnCompleteListener
          manager.launchReviewFlow(activity, req.result).addOnCompleteListener { done ->
            Log.i("S0", "review flow done ok=${done.isSuccessful} fake=${BuildConfig.DEBUG}")
          }
        }
      } catch (e: Exception) {
        Log.e("S0", "review failed: $e")
      }
    }
    return true
  }
}
