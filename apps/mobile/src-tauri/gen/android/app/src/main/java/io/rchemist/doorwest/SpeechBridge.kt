package io.rchemist.doorwest

import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.util.Log
import android.webkit.JavascriptInterface
import android.webkit.WebView
import java.util.Locale

// 읽기 화면의 읽어 주기: 글 하나를 문서 언어 음성(TextToSpeech)으로 읽어 준다. 어느 글을 언제 읽을지·강조는 웹 화면이 정한다.
// 웹은 speak(글, 속도, 번호, 언어)로 한 번에 하나씩 맡기고, 시작·끝·실패는 window.__dwSpeech(종류, 번호)로 받는다.
// 언어는 BCP-47 태그(ko-KR·vi-VN 등). 요청 언어 음성이 없으면 기기 기본 언어로 대신 읽고 fallback을 한 번 보내며,
// 기본 언어로도 못 읽으면 nodata를 보낸다(어떤 음성으로도 못 읽음). 같은 언어를 또 맡기면 설정을 다시 하지 않는다.
// 종류: start · end · fallback · error · nodata. 번호는 웹이 정한 요청 번호다.
// 엔진은 처음 읽을 때 만든다(앱을 열 때마다 음성 엔진을 깨우지 않는다). 모든 TextToSpeech 호출은 UI 스레드에서 한다.
class SpeechBridge(private val activity: MainActivity, private val webView: WebView) {
  private class Req(val text: String, val rate: Float, val id: Int, val lang: String)

  private var tts: TextToSpeech? = null
  private var ready = false
  // 엔진에 지금 설정한 문서 언어. null은 엔진이 기기 기본 언어로 대신 읽는 중(defaultFor와 짝)이라는 뜻도 있다.
  private var setLang: String? = null
  // 요청 언어 음성이 없어 기기 기본 언어로 대신 읽고 있는 요청 언어. 이 언어를 또 맡기면 재설정·fallback 없이 읽는다.
  private var defaultFor: String? = null
  private var pending: Req? = null
  private var focus: AudioFocusRequest? = null

  // 예전 웹(3인자 호출)도 받게 한다: 한국어로 읽는다.
  @JavascriptInterface
  fun speak(text: String, rate: Double, id: Int): Boolean = speak(text, rate, id, "ko-KR")

  @JavascriptInterface
  fun speak(text: String, rate: Double, id: Int, lang: String): Boolean {
    if (text.isBlank() || id <= 0) return false
    val req = Req(text, rate.toFloat().coerceIn(0.5f, 2.0f), id, if (lang.isBlank()) "ko-KR" else lang)
    activity.runOnUiThread { start(req) }
    return true
  }

  @JavascriptInterface
  fun stop() {
    activity.runOnUiThread { halt() }
  }

  // 화면을 떠나거나 앱이 끝날 때 엔진을 놓는다.
  fun shutdown() {
    activity.runOnUiThread {
      halt()
      tts?.shutdown()
      tts = null
      ready = false
      setLang = null
      defaultFor = null
    }
  }

  private fun start(req: Req) {
    pending = req
    val engine = tts
    if (engine == null) {
      tts = TextToSpeech(activity.applicationContext) { status -> onInit(status) }
    } else if (ready) {
      flush()
    }
  }

  private fun onInit(status: Int) {
    val engine = tts
    if (status != TextToSpeech.SUCCESS || engine == null) {
      Log.e("S0", "tts init failed: $status")
      tts?.shutdown()
      tts = null
      tell("error", pending)
      pending = null
      return
    }
    engine.setAudioAttributes(
      AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
        .build()
    )
    engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
      override fun onStart(utteranceId: String?) = notify("start", utteranceId)
      override fun onDone(utteranceId: String?) = notify("end", utteranceId)
      @Deprecated("Deprecated in Java")
      override fun onError(utteranceId: String?) = notify("error", utteranceId)
      override fun onError(utteranceId: String?, errorCode: Int) = notify("error", utteranceId)
    })
    ready = true
    Log.i("S0", "tts ready")
    flush()
  }

  // 읽기 전에 요청 언어를 엔진에 맞춘다. 그 언어 음성이 없으면 기기 기본 언어로 대신 읽는다(fallback 한 번),
  // 기본 언어 음성까지 없으면 nodata(어떤 음성으로도 못 읽음)다.
  private fun flush() {
    val req = pending ?: return
    val engine = tts ?: return
    val want = req.lang
    if (want != setLang && want != defaultFor) {
      val r = engine.setLanguage(Locale.forLanguageTag(want))
      if (r == TextToSpeech.LANG_MISSING_DATA || r == TextToSpeech.LANG_NOT_SUPPORTED) {
        val d = engine.setLanguage(Locale.getDefault())
        if (d == TextToSpeech.LANG_MISSING_DATA || d == TextToSpeech.LANG_NOT_SUPPORTED) {
          pending = null
          tell("nodata", req)
          return
        }
        setLang = null
        defaultFor = want
        tell("fallback", req)
      } else {
        setLang = want
        defaultFor = null
      }
    }
    if (req.text.length > TextToSpeech.getMaxSpeechInputLength()) {
      pending = null
      tell("error", req)
      return
    }
    pending = null
    grabFocus()
    engine.setSpeechRate(req.rate)
    val r = engine.speak(req.text, TextToSpeech.QUEUE_FLUSH, null, req.id.toString())
    if (r != TextToSpeech.SUCCESS) tell("error", req)
  }

  private fun halt() {
    pending = null
    tts?.stop()
    dropFocus()
  }

  // 다른 앱의 음악은 잠깐 낮춘다(읽기가 끝나거나 멈추면 돌려준다).
  private fun grabFocus() {
    val am = activity.getSystemService(android.content.Context.AUDIO_SERVICE) as? AudioManager ?: return
    if (Build.VERSION.SDK_INT >= 26) {
      if (focus != null) return
      val f = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
        .setAudioAttributes(
          AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
            .build()
        )
        .build()
      focus = f
      am.requestAudioFocus(f)
    } else {
      @Suppress("DEPRECATION")
      am.requestAudioFocus(null, AudioManager.STREAM_MUSIC, AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
    }
  }

  private fun dropFocus() {
    val am = activity.getSystemService(android.content.Context.AUDIO_SERVICE) as? AudioManager ?: return
    if (Build.VERSION.SDK_INT >= 26) {
      focus?.let { am.abandonAudioFocusRequest(it) }
      focus = null
    } else {
      @Suppress("DEPRECATION")
      am.abandonAudioFocus(null)
    }
  }

  private fun notify(kind: String, utteranceId: String?) {
    val id = utteranceId?.toIntOrNull() ?: return
    send(kind, id)
  }

  private fun tell(kind: String, req: Req?) {
    if (req != null) send(kind, req.id)
  }

  // 엔진 콜백은 UI 스레드가 아닐 수 있다. 웹 호출은 UI 스레드에서.
  private fun send(kind: String, id: Int) {
    activity.runOnUiThread {
      webView.evaluateJavascript("window.__dwSpeech&&window.__dwSpeech('$kind',$id)", null)
    }
  }
}
