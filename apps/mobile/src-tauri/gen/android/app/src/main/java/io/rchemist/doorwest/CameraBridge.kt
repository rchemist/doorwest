package io.rchemist.doorwest

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.Rect
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.hardware.display.DisplayManager
import android.net.Uri
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import org.json.JSONArray
import org.json.JSONObject

// 자체 촬영 다리: 카메라 미리보기를 웹뷰 뒤에 깔고 웹이 위를 그린다.
// 웹은 window.DoorWestCamera로 부르고 답은 window.__dwCamOpen·__dwCamFrame·__dwCamShot으로 온다.
// 찍은 사진은 files/scan-tmp/cap/<n>.jpg에 쓴다(Rust scan_read·scan_clean이 이 폴더를 읽고 지운다).
class CameraBridge(private val activity: MainActivity) {
  private var webView: WebView? = null
  private var previewView: PreviewView? = null
  private var camera: Camera? = null
  private var provider: ProcessCameraProvider? = null
  private var imageAnalysis: ImageAnalysis? = null
  private var imageCapture: ImageCapture? = null
  // 세션 상태: 웹이 원하는지(sessionWanted)와 실제로 카메라가 묶였는지(sessionActive).
  @Volatile private var sessionWanted = false
  @Volatile private var sessionActive = false
  private var shotBusy = false
  // 권한을 묻는 동안 붙잡아 두는 book 값(허용하면 이어서 연다).
  private var pendingBook = false
  // 투명하게 만들기 전의 배경 — close()에서 되돌린다.
  private var webViewBg: android.graphics.drawable.Drawable? = null
  private var parentBg: android.graphics.drawable.Drawable? = null

  // 분석 스레드: 초당 최대 10장(목표 10/s). 촬영 저장은 별도 스레드(디코드·압축이 1초 내외).
  private val analyzer = Executors.newSingleThreadExecutor { r -> Thread(r, "dw-cam-anal").apply { isDaemon = true } }
  private val shotExec = Executors.newSingleThreadExecutor { r -> Thread(r, "dw-cam-shot").apply { isDaemon = true } }
  @Volatile private var lastAnalyze = 0L
  private val shotNo = AtomicInteger(1)

  // 자이로 크기(rad/s)의 최신 값. 웹이 motion < 0.15로 손 떨림을 판정한다.
  @Volatile private var gyroMag = 0.0
  private val sensorListener = object : SensorEventListener {
    override fun onSensorChanged(e: SensorEvent) {
      if (e.sensor.type == Sensor.TYPE_GYROSCOPE) {
        val x = e.values[0].toDouble()
        val y = e.values[1].toDouble()
        val z = e.values[2].toDouble()
        gyroMag = Math.sqrt(x * x + y * y + z * z)
      }
    }
    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}
  }

  // 프레임율·선명도·움직임 1초 요약 로그(S0). 이미지 내용은 절대 남기지 않는다 — 수치만.
  private val rateLock = Any()
  private var rateStart = 0L
  private var rateFrames = 0
  private var rateSharpMin = 1.0
  private var rateSharpMax = 0.0
  private var rateMotionMax = 0.0

  // Rust 탐지 JNI가 아직 없으면(W1 미착지) UnsatisfiedLinkError가 한 번 나고, 그 뒤로 quad는 null만 보낸다.
  @Volatile private var detectBroken = false

  // 화면 회전 동기화(분석 프레임마다 확인 — 위 syncRotation 주석). 시스템 서비스는 액티비티가
  // 만들어지기 전(onCreate 이전 필드 초기화)에는 못 얻으므로 lazy로 둔다(첫 분석 때 얻는다).
  private val displays: DisplayManager? by lazy { activity.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager }
  private var lastRotation = -1

  // 권한 결과 등록은 STARTED 전이어야 하므로 만들 때 등록한다(ScanBridge와 같은 이유).
  private val permissionLauncher = activity.registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
    if (!sessionWanted) return@registerForActivityResult // 도중에 close된 경우: 아무것도 안 한다
    if (granted) startSession(pendingBook) else openResult(false, "denied")
  }

  fun attach(view: WebView) { webView = view }

  /** 촬영 세션을 연다. json: {"book":bool}. 권한은 처음 한 번만 묻는다.
   * 항상 true를 돌려주고 답은 window.__dwCamOpen으로 온다:
   * {"ok":true} 또는 {"ok":false,"reason":"denied"|"unavailable"}. */
  @JavascriptInterface
  fun open(json: String): Boolean {
    val book = try { JSONObject(json).optBoolean("book", false) } catch (e: Exception) { false }
    if (sessionActive) { openResult(true, null); return true } // 두 번 열면 곧바로 성공
    if (!activity.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) {
      openResult(false, "unavailable")
      return true
    }
    sessionWanted = true
    if (ContextCompat.checkSelfPermission(activity, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
      startSession(book)
    } else {
      pendingBook = book
      activity.runOnUiThread { permissionLauncher.launch(Manifest.permission.CAMERA) }
    }
    return true
  }

  /** 센서 해상도로 찍는다. 세션이 없거나 이미 찍는 중이면 false(답 없음). 찍히면 true를 돌려주고
   * window.__dwCamShot({"path","w","h","quad":null})로 답한다. 사진 기준 윤곽(quad)은 라즈
   * scan_crop이 사진에서 다시 찾는다. 찍기 실패는 __dwCamShot(null)을 보낸다. */
  @JavascriptInterface
  fun shoot(): Boolean {
    val capture = imageCapture ?: return false
    synchronized(this) {
      if (shotBusy) return false
      shotBusy = true
    }
    capture.takePicture(shotExec, object : ImageCapture.OnImageCapturedCallback() {
      override fun onCaptureSuccess(image: ImageProxy) {
        val shot = try {
          saveShot(image)
        } catch (e: Exception) {
          Log.e("S0", "shot save failed: ${e.javaClass.simpleName}: ${e.message}")
          null
        } finally {
          image.close()
          synchronized(this@CameraBridge) { shotBusy = false }
        }
        shotResult(shot)
      }

      override fun onError(exception: ImageCaptureException) {
        Log.e("S0", "shoot failed: error=${exception.imageCaptureError} ${exception.message}")
        synchronized(this@CameraBridge) { shotBusy = false }
        shotResult(null)
      }
    })
    return true
  }

  @JavascriptInterface
  fun torch(on: Boolean) {
    activity.runOnUiThread { camera?.cameraControl?.enableTorch(on) }
  }

  /** 세션을 닫는다: 미리보기를 떼고 웹뷰 배경을 되돌린다. 두 번 불려도 안전하다.
   * 화면이 어떻게 끝나도(완료·닫기·예외·앱 뒤로) 웹이 부른다. */
  @JavascriptInterface
  fun close() {
    sessionWanted = false
    activity.runOnUiThread { releaseSession() }
  }

  /** 권한 거절 화면의 [설정 열기]: 이 앱의 앱 정보(시스템 설정) 화면을 연다. */
  @JavascriptInterface
  fun openSettings() {
    val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + activity.packageName))
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    activity.startActivity(intent)
  }

  /** 액티비티가 죽을 때 MainActivity.onDestroy에서 부른다(센서·표시 감지자를 푼다). */
  fun release() {
    sessionWanted = false
    activity.runOnUiThread { releaseSession() }
  }

  // ── 세션 열기 ──

  private fun startSession(book: Boolean) {
    activity.runOnUiThread {
      val view = webView
      if (view == null || !sessionWanted) { openResult(false, "unavailable"); return@runOnUiThread }
      try {
        val future = ProcessCameraProvider.getInstance(activity)
        future.addListener({
          try {
            if (!sessionWanted || sessionActive) return@addListener // 도중에 close됐거나 이미 열렸다
            val provider = future.get()
            this.provider = provider
            if (!provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) {
              releaseSession()
              openResult(false, "unavailable")
              return@addListener
            }
            attachPreview(view)
            bind(provider, view)
            sessionActive = true
            startSensors()
            openResult(true, null)
          } catch (e: Exception) {
            Log.e("S0", "camera open failed: ${e.javaClass.simpleName}: ${e.message}")
            releaseSession()
            openResult(false, "unavailable")
          }
        }, ContextCompat.getMainExecutor(activity))
      } catch (e: Exception) {
        Log.e("S0", "camera init failed: ${e.javaClass.simpleName}: ${e.message}")
        releaseSession()
        openResult(false, "unavailable")
      }
    }
  }

  /** 웹뷰 아래에 미리보기를 깐다: 웹뷰 부모(wry가 WebView를 setContentView하므로 android.R.id.content
   * FrameLayout)의 0번 자리에 TextureView(implementationMode COMPATIBLE)를 넣고 웹뷰 배경을 투명으로
   * 만든다. 부모 배경이 불투명하면 카메라가 가려지므로 함께 비우고, 둘 다 close()에서 되돌린다. */
  private fun attachPreview(view: WebView) {
    if (previewView != null) return
    val parent = view.parent as? ViewGroup ?: throw IllegalStateException("webview has no view parent")
    val pv = PreviewView(activity)
    pv.implementationMode = PreviewView.ImplementationMode.COMPATIBLE
    webViewBg = view.background
    parentBg = parent.background
    view.setBackgroundColor(Color.TRANSPARENT)
    parent.background = null
    parent.addView(pv, 0, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
    previewView = pv
  }

  /** 미리보기·분석·촬영 세 용도를 액티비티 수명에 묶는다. 앱이 뒤로 가면(ON_STOP) CameraX가 스스로
   * 끊고 돌아오면 다시 연다(close를 부른 게 아니면) — 수명 연결은 이 한 줄로 끝난다(수명 규칙). */
  private fun bind(provider: ProcessCameraProvider, view: WebView) {
    // 미리보기와 분석 스트림을 같은 4:3으로 맞춰 시야(FOV)를 같게 한다. 그래야 quad를 미리보기
    // 좌표로 옮길 때 FILL_CENTER 중앙 자르기만 보정하면 된다(보고서의 좌표 사상 참조).
    val fourThree = ResolutionSelector.Builder()
      .setAspectRatioStrategy(AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY)
      .build()
    val preview = Preview.Builder().setResolutionSelector(fourThree).build()
    // 표면 공급을 반드시 PreviewView에 연결한다 — 빠뜨리면 용도는 묶여도 프레임이 화면으로
    // 가지 않아 TextureView가 초기 검정만 그린다(기기 실측으로 잡은 결함).
    previewView?.let { preview.setSurfaceProvider(it.surfaceProvider) }
    // 분석 입력은 ~640px(4:3)로 묶는다. 긴 변 480 줄이기 전 단계라 비용이 작다.
    val analysisBound = ResolutionSelector.Builder()
      .setAspectRatioStrategy(AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY)
      .setResolutionStrategy(
        ResolutionStrategy(android.util.Size(640, 480), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
      )
      .build()
    val analysis = ImageAnalysis.Builder()
      .setResolutionSelector(analysisBound)
      .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
      .build()
    analysis.setAnalyzer(analyzer, ::analyze)
    val capture = ImageCapture.Builder()
      .setCaptureMode(ImageCapture.CAPTURE_MODE_MAXIMIZE_QUALITY) // 해상도는 기본 전략(센서 최대 4:3)
      .build()
    val rot = view.display?.rotation ?: android.view.Surface.ROTATION_0
    analysis.targetRotation = rot
    capture.targetRotation = rot
    camera = provider.bindToLifecycle(activity, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis, capture)
    imageAnalysis = analysis
    imageCapture = capture
  }

  /** 화면 회전이 바뀌면 용도들의 targetRotation을 맞춘다(액티비티는 회전에 재만들어지지 않는다).
   * 표시 감지자(DisplayListener)는 API 36에서 이름이 바뀌어(registerListener → registerDisplayListener)
   * 기기별로 갈리므로, 분석 프레임마다(초 10회) 화면 회전을 읽어 맞춘다 — 감지자 없이도 같은 효과. */
  private fun syncRotation() {
    val rot = displays?.getDisplay(android.view.Display.DEFAULT_DISPLAY)?.rotation ?: return
    if (rot == lastRotation) return
    lastRotation = rot
    imageAnalysis?.targetRotation = rot
    imageCapture?.targetRotation = rot
  }

  private fun startSensors() {
    val sm = activity.getSystemService(Context.SENSOR_SERVICE) as? SensorManager ?: return
    sm.getDefaultSensor(Sensor.TYPE_GYROSCOPE)?.let {
      sm.registerListener(sensorListener, it, SensorManager.SENSOR_DELAY_GAME)
    }
  }

  private fun openResult(ok: Boolean, reason: String?) {
    val json = if (ok) JSONObject().put("ok", true)
    else JSONObject().put("ok", false).put("reason", reason ?: "unavailable")
    activity.runOnUiThread {
      webView?.evaluateJavascript("window.__dwCamOpen&&window.__dwCamOpen($json)", null)
    }
  }

  // ── 분석 ──

  /** 분석 한 프레임(초당 최대 10장): Y 평면을 긴 변 480으로 줄여 Rust 탐지에 넘기고, 날카로움·
   * 움직임과 함께 웹에 알린다. Rust 탐지(nativeDetect)가 아직 없으면 UnsatisfiedLinkError가 한 번
   * 나고, 그 뒤로 quad는 null만 보낸다. 로그는 수치 요약 1초에 한 줄뿐이고 내용은 남기지 않는다. */
  private fun analyze(proxy: ImageProxy) {
    try {
      if (!sessionActive) return
      val now = SystemClock.elapsedRealtime()
      if (now - lastAnalyze < MIN_INTERVAL_MS) return
      lastAnalyze = now
      syncRotation()
      val gray = downscaleGray(proxy) ?: return
      val rotation = proxy.imageInfo.rotationDegrees
      val sharp = sharpness(gray)
      var quad: FloatArray? = null
      if (!detectBroken) {
        quad = try {
          nativeDetect(gray.w, gray.h, gray.data)
        } catch (e: UnsatisfiedLinkError) {
          detectBroken = true
          Log.w("S0", "nativeDetect unavailable (${e.javaClass.simpleName}) — quad null로 대체")
          null
        }
      }
      postFrame(quad, rotation, gray.w, gray.h, gyroMag, sharp)
    } finally {
      proxy.close()
    }
  }

  /** 라즈 문서 탐지(W1 capture::detect_quad의 JNI 예정). 8개 0..1(TL,TR,BR,BL) 또는 null.
   * 심볼이 아직 없으면 UnsatisfiedLinkError — analyze에서 한 번만 잡아 flag로 전환한다. */
  private external fun nativeDetect(w: Int, h: Int, gray: ByteArray): FloatArray?

  /** 분석 프레임의 crop 영역(Y 평면)을 긴 변 480까지 가장 가까운 이웃 줄이기로 gray로 만든다.
   * cropRect만 뽑는 이유: 미리보기에 보이는 영역이 crop이어야 quad 좌표계가 미리보기와 맞는다.
   * 버퍼에서는 줄 단위로 한 번에 읽는다(픽셀마다 버퍼를 읽으면 JNI 호출이 픽셀 수만큼 나가 느리다). */
  private fun downscaleGray(proxy: ImageProxy): Gray? {
    val plane = proxy.planes.getOrNull(0) ?: return null
    val crop: Rect = proxy.cropRect
    val cw = crop.width()
    val ch = crop.height()
    if (cw <= 0 || ch <= 0) return null
    val scale = DETECT_SIDE.toFloat() / maxOf(cw, ch)
    val tw = maxOf(1, (cw * scale).toInt())
    val th = maxOf(1, (ch * scale).toInt())
    val buf = plane.buffer
    buf.rewind()
    val rowStride = plane.rowStride
    val pixStride = plane.pixelStride
    // 한 줄을 통째로 읽어 자바 배열에서 샘플링한다. pixStride 1이 아니면 걸친 폭만큼 읽는다.
    val span = (cw - 1) * pixStride + 1
    val row = ByteArray(span)
    val out = ByteArray(tw * th)
    for (r in 0 until th) {
      val sy = crop.top + r * ch / th
      buf.position(sy * rowStride + crop.left * pixStride)
      buf.get(row, 0, span)
      val o = r * tw
      for (c in 0 until tw) {
        out[o + c] = row[c * cw / tw * pixStride]
      }
    }
    return Gray(out, tw, th)
  }

  private class Gray(val data: ByteArray, val w: Int, val h: Int)

  /** 날카로움: 줄인 프레임에 3x3 라플라스를 깔고 반응의 분산을 구해 0..1로 줄인다.
   * 정규화: min(1, 분산 / 2000). 분산 2000은 보통 빛에서 종이에 선 글자가 선명히 찍힌 사진의
   * 값이다 — 근거 실측은 보고서에 기록한다. */
  private fun sharpness(g: Gray): Double {
    if (g.w < 3 || g.h < 3) return 0.0
    var sum = 0.0
    var sumSq = 0.0
    var n = 0
    for (y in 1 until g.h - 1) {
      val row = y * g.w
      for (x in 1 until g.w - 1) {
        val c = g.data[row + x].toInt() and 0xFF
        val l = (4 * c
          - (g.data[row + x - 1].toInt() and 0xFF)
          - (g.data[row + x + 1].toInt() and 0xFF)
          - (g.data[row - g.w + x].toInt() and 0xFF)
          - (g.data[row + g.w + x].toInt() and 0xFF)).toDouble()
        sum += l
        sumSq += l * l
        n++
      }
    }
    if (n == 0) return 0.0
    val mean = sum / n
    val variance = sumSq / n - mean * mean
    return if (variance <= 0.0) 0.0 else minOf(1.0, variance / SHARP_FULL)
  }

  /** 프레임을 웹에 알린다: {"quad":[..8]|null,"motion":n,"sharp":n}. quad는 미리보기(PreviewView
   * FILL_CENTER) 좌표 0..1 — 회전과 중앙 자르기 보정은 웹뷰 크기를 읽을 수 있는 UI 스레드에서 한다. */
  private fun postFrame(quad: FloatArray?, rotation: Int, frameW: Int, frameH: Int, motion: Double, sharp: Double) {
    var line: String? = null
    synchronized(rateLock) {
      if (motion > rateMotionMax) rateMotionMax = motion
      if (sharp < rateSharpMin) rateSharpMin = sharp
      if (sharp > rateSharpMax) rateSharpMax = sharp
      rateFrames++
      val now = SystemClock.elapsedRealtime()
      if (now - rateStart >= 1000) {
        line = String.format(
          java.util.Locale.US, "cam fps=%d sharp=%.2f~%.2f motion=%.2f",
          rateFrames, rateSharpMin, rateSharpMax, rateMotionMax
        )
        rateStart = now
        rateFrames = 0
        rateSharpMin = 1.0
        rateSharpMax = 0.0
        rateMotionMax = 0.0
      }
    }
    line?.let { Log.d("S0", it) }
    activity.runOnUiThread {
      val pv = previewView ?: return@runOnUiThread
      val viewW = pv.width
      val viewH = pv.height
      if (viewW <= 0 || viewH <= 0) return@runOnUiThread // 아직 배치 전
      val visible = if (quad != null) toPreviewCoords(quad, frameW, frameH, rotation, viewW, viewH) else null
      val json = JSONObject()
        .put("quad", visible?.let { q -> JSONArray().also { a -> for (v in q) a.put(v.toDouble()) } } ?: JSONObject.NULL)
        .put("motion", motion)
        .put("sharp", sharp)
      webView?.evaluateJavascript("window.__dwCamFrame&&window.__dwCamFrame($json)", null)
    }
  }

  /** 분석 좌표(crop 프레임 0..1, 왼위 원점)를 미리보기 좌표 0..1로 옮긴다.
   * 1) 회전: 버퍼를 imageInfo.rotationDegrees만큼 시계 방향으로 돌려야 화면과 같아진다.
   *    돌린 이미지에서 점 (xn,yn)의 자리: 90°→(1-yn,xn), 180°→(1-xn,1-yn), 270°→(yn,1-xn).
   * 2) FILL_CENTER: 미리보기·분석 스트림이 같은 4:3이라 시야가 같다. 뷰를 덮을 배율
   *    s = max(viewW/fw, viewH/fh)로 키운 뒤 중앙 맞춤 여백(dx,dy)을 더하고 뷰 크기로 나눈다. */
  private fun toPreviewCoords(quad: FloatArray, frameW: Int, frameH: Int, rotation: Int, viewW: Int, viewH: Int): FloatArray {
    val q = FloatArray(8)
    System.arraycopy(quad, 0, q, 0, 8)
    var fw = frameW
    var fh = frameH
    when (rotation) {
      90 -> {
        var i = 0
        while (i < 8) { val x = q[i]; val y = q[i + 1]; q[i] = 1f - y; q[i + 1] = x; i += 2 }
        fw = frameH; fh = frameW
      }
      180 -> {
        var i = 0
        while (i < 8) { q[i] = 1f - q[i]; q[i + 1] = 1f - q[i + 1]; i += 2 }
      }
      270 -> {
        var i = 0
        while (i < 8) { val x = q[i]; val y = q[i + 1]; q[i] = y; q[i + 1] = 1f - x; i += 2 }
        fw = frameH; fh = frameW
      }
    }
    val s = maxOf(viewW.toFloat() / fw, viewH.toFloat() / fh)
    val dx = (viewW - fw * s) / 2f
    val dy = (viewH - fh * s) / 2f
    var i = 0
    while (i < 8) {
      q[i] = (q[i] * fw + dx) / viewW
      q[i + 1] = (q[i + 1] * fh + dy) / viewH
      i += 2
    }
    return q
  }

  // ── 촬영 ──

  private class Shot(val path: String, val w: Int, val h: Int)

  /** JPEG 버퍼를 풀어 EXIF가 가리키는 회전을 픽셀에 실제로 적용하고 품질 95로 쓴다.
   * BitmapFactory는 EXIF 회전을 무시하므로 imageInfo.rotationDegrees로 직접 돌린다. 새로 압축하며
   * 쓰기 때문에 내보내는 파일은 EXIF 태그 없이 곧은 픽셀이다(읽는 쪽이 EXIF를 보나 보지 않나 무관). */
  private fun saveShot(image: ImageProxy): Shot {
    if (image.format != ImageFormat.JPEG) throw IllegalStateException("format ${image.format}")
    val buf = image.planes[0].buffer
    val bytes = ByteArray(buf.remaining())
    buf.get(bytes)
    var bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
      ?: throw IllegalStateException("jpeg decode failed")
    val rot = image.imageInfo.rotationDegrees
    if (rot != 0) {
      val m = Matrix()
      m.postRotate(rot.toFloat())
      val turned = Bitmap.createBitmap(bmp, 0, 0, bmp.width, bmp.height, m, true)
      if (turned !== bmp) bmp.recycle()
      bmp = turned
    }
    val dir = File(activity.filesDir, "scan-tmp/cap")
    dir.mkdirs()
    val f = File(dir, "${shotNo.getAndIncrement()}.jpg")
    f.outputStream().use { bmp.compress(Bitmap.CompressFormat.JPEG, 95, it) }
    val shot = Shot(f.absolutePath, bmp.width, bmp.height)
    bmp.recycle()
    Log.i("S0", "shot ${f.name} ${shot.w}x${shot.h} bytes=${f.length()}")
    return shot
  }

  private fun shotResult(shot: Shot?) {
    // 실패는 null(JSON 그대로) — 웹이 "답 없음"과 "찍기 실패"를 가를 수 있게 한다.
    val json = if (shot == null) "null"
    else JSONObject().put("path", shot.path).put("w", shot.w).put("h", shot.h).put("quad", JSONObject.NULL).toString()
    activity.runOnUiThread {
      webView?.evaluateJavascript("window.__dwCamShot&&window.__dwCamShot($json)", null)
    }
  }

  // ── 닫기·수명 ──

  private fun stopSensors() {
    (activity.getSystemService(Context.SENSOR_SERVICE) as? SensorManager)?.unregisterListener(sensorListener)
  }

  private fun releaseSession() {
    sessionActive = false
    stopSensors()
    try { provider?.unbindAll() } catch (e: Exception) { Log.w("S0", "unbind failed: ${e.message}") }
    camera = null
    provider = null
    imageAnalysis = null
    imageCapture = null
    val view = webView ?: return
    val parent = view.parent as? ViewGroup
    previewView?.let { parent?.removeView(it) }
    previewView = null
    webViewBg?.let { view.background = it }
    webViewBg = null
    parentBg?.let { parent?.background = it }
    parentBg = null
  }

  companion object {
    private const val MIN_INTERVAL_MS = 100L // 초당 최대 10장
    private const val DETECT_SIDE = 480      // Rust 탐지 입력의 긴 변
    // 날카로움 정규화: 라플라스 반응 분산이 이 값이면 1.0. 근거는 보고서에.
    private const val SHARP_FULL = 2000.0
  }
}
