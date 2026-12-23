package io.rchemist.doorwest

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.Log
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import com.google.mlkit.vision.documentscanner.GmsDocumentScannerOptions
import com.google.mlkit.vision.documentscanner.GmsDocumentScanning
import com.google.mlkit.vision.documentscanner.GmsDocumentScanningResult
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.Text
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.korean.KoreanTextRecognizerOptions
import java.io.File
import java.io.IOException
import org.json.JSONArray
import org.json.JSONObject

// 웹 화면이 종이 스캔을 띄우는 다리. Google ML Kit 문서 스캐너(Google Play 서비스가 화면·처리를 맡는다).
// 결과 쪽 JPEG를 긴 변 2000px 이하·품질 80으로 줄여 files/scan-tmp/page-N.jpg로 쓰고
// (Rust scan_read·scan_clean이 iOS와 같이 이 폴더를 읽고 지운다) 경로 목록을 window.__dwScanDone(json)으로 돌려준다.
// json: {supported:boolean, paths:string[]}. 취소·실패는 paths가 빈 목록이다.
// 쪽 글자 인식은 ML Kit 글자 인식 v2(한국어)로 기기 안에서 한다. 인식한 글은 로그에 남기지 않는다.
class ScanBridge(private val activity: MainActivity) {
  private var webView: WebView? = null
  private var busy = false

  // 액티비티 결과 등록은 STARTED 전에 해야 하므로 MainActivity.onCreate에서 만든다.
  private val launcher: ActivityResultLauncher<IntentSenderRequest> =
    activity.registerForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { r ->
      if (r.resultCode != Activity.RESULT_OK) return@registerForActivityResult done(true, emptyList())
      val res = GmsDocumentScanningResult.fromActivityResultIntent(r.data)
      val uris = res?.pages?.map { it.imageUri } ?: emptyList()
      Thread {
        done(true, runCatching { save(uris) }.getOrElse { Log.e("S0", "scan save failed: $it"); emptyList() })
      }.start()
    }

  fun attach(view: WebView) { webView = view }

  @JavascriptInterface
  fun start(): Boolean {
    if (busy) return false
    busy = true
    val options = GmsDocumentScannerOptions.Builder()
      .setGalleryImportAllowed(true)
      .setPageLimit(20)
      .setResultFormats(GmsDocumentScannerOptions.RESULT_FORMAT_JPEG)
      .setScannerMode(GmsDocumentScannerOptions.SCANNER_MODE_FULL)
      .build()
    GmsDocumentScanning.getClient(options).getStartScanIntent(activity)
      .addOnSuccessListener { sender -> launcher.launch(IntentSenderRequest.Builder(sender).build()) }
      .addOnFailureListener { e ->
        Log.e("S0", "scan unavailable: $e")
        done(false, emptyList())
      }
    return true
  }

  private fun save(uris: List<Uri>): List<String> {
    val dir = File(activity.filesDir, "scan-tmp")
    dir.deleteRecursively()
    dir.mkdirs()
    val out = ArrayList<String>()
    for ((i, uri) in uris.withIndex()) {
      val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
      activity.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
      val longSide = maxOf(bounds.outWidth, bounds.outHeight)
      if (longSide <= 0) continue
      var sample = 1
      while (longSide / (sample * 2) >= MAX_SIDE) sample *= 2
      var bmp = activity.contentResolver.openInputStream(uri)?.use {
        BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inSampleSize = sample })
      } ?: continue
      val big = maxOf(bmp.width, bmp.height)
      if (big > MAX_SIDE) {
        val k = MAX_SIDE.toFloat() / big
        val scaled = Bitmap.createScaledBitmap(bmp, (bmp.width * k).toInt().coerceAtLeast(1), (bmp.height * k).toInt().coerceAtLeast(1), true)
        if (scaled !== bmp) bmp.recycle()
        bmp = scaled
      }
      val f = File(dir, "page-${i + 1}.jpg")
      f.outputStream().use { bmp.compress(Bitmap.CompressFormat.JPEG, 80, it) }
      bmp.recycle()
      out.add(f.absolutePath)
    }
    Log.i("S0", "scan pages=${out.size}")
    return out
  }

  private fun done(supported: Boolean, paths: List<String>) {
    busy = false
    val json = JSONObject().put("supported", supported).put("paths", JSONArray(paths)).toString()
    activity.runOnUiThread {
      webView?.evaluateJavascript("window.__dwScanDone&&window.__dwScanDone($json)", null)
    }
  }

  // ── 쪽 글자 인식(OCR) ──

  /** 글 한 줄. 좌표는 쪽 이미지 기준 0~1, 왼쪽 위가 원점(iOS·웹 OcrLine과 같은 모양). */
  private class OcrLine(val text: String, val x: Double, val y: Double, val w: Double, val h: Double)

  /** 웹(scan-native.ts ocrPage)이 부른다: scan-tmp 안의 JPEG를 읽어 글 줄을 window.__dwOcrDone(id, json)으로 돌려준다.
   * true면 답이 온다(실패·글자 없는 쪽은 빈 목록). 경로가 scan-tmp 밖이거나 파일이 아니면 false(답 없음). */
  @JavascriptInterface
  fun ocr(id: Int, path: String): Boolean {
    val file = scanFile(path) ?: return false
    val image = try { InputImage.fromFilePath(activity, Uri.fromFile(file)) } catch (e: IOException) { return false }
    val recognizer = TextRecognition.getClient(KoreanTextRecognizerOptions.Builder().build())
    recognizer.process(image)
      .addOnSuccessListener { deliverOcr(id, ocrLines(it, image)) }
      .addOnFailureListener { e -> Log.w("S0", "ocr failed: ${e.javaClass.simpleName}"); deliverOcr(id, emptyList()) }
      .addOnCompleteListener { recognizer.close() }
    return true
  }

  /** scan-tmp 안의 보통 파일만. 심볼릭 링크로 바깥으로 나가는 파일은 null. */
  private fun scanFile(path: String): File? {
    val file: File
    val root: File
    try {
      file = File(path).canonicalFile
      root = File(activity.filesDir, "scan-tmp").canonicalFile
    } catch (e: IOException) {
      return null
    }
    val inside = file.path == root.path || file.path.startsWith(root.path + File.separator)
    return if (inside && file.isFile) file else null
  }

  /** 인식 결과에서 줄만: 상자가 없는 줄·빈 글은 뺀다. 상자는 픽셀(왼쪽 위 원점)이라 이미지 크기로 나눠 0~1로 한다. */
  private fun ocrLines(text: Text, image: InputImage): List<OcrLine> {
    val out = ArrayList<OcrLine>()
    val width = image.width.toDouble()
    val height = image.height.toDouble()
    if (width <= 0.0 || height <= 0.0) return out
    for (block in text.textBlocks) {
      for (line in block.lines) {
        val box = line.boundingBox ?: continue
        val content = line.text.trim()
        if (content.isEmpty() || box.width() <= 0 || box.height() <= 0) continue
        out.add(OcrLine(content, box.left / width, box.top / height, box.width() / width, box.height() / height))
      }
    }
    return out
  }

  /** 결과를 웹에 돌려준다. 인식한 글은 로그에 남기지 않는다. */
  private fun deliverOcr(id: Int, lines: List<OcrLine>) {
    val json = JSONArray()
    for (line in lines) {
      json.put(JSONObject().put("text", line.text).put("x", line.x).put("y", line.y).put("w", line.w).put("h", line.h))
    }
    // quote가 따옴표·역슬래시·제어 글자를 감싸 줘서 글 내용이 스크립트로 풀리지 않는다.
    val script = "window.__dwOcrDone&&window.__dwOcrDone($id,${JSONObject.quote(json.toString())})"
    activity.runOnUiThread { webView?.evaluateJavascript(script, null) }
  }

  companion object { private const val MAX_SIDE = 2000 }
}
