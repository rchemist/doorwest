package io.rchemist.doorwest

import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PdfExport
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintDocumentInfo
import android.print.PrintManager
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.Toast
import android.webkit.JavascriptInterface
import android.webkit.WebView
import java.io.File
import org.json.JSONObject
import java.io.FileInputStream
import java.io.FileOutputStream

// 웹 화면이 OS 인쇄 화면(프린터로 보내기·PDF로 저장)을 띄우는 다리.
// - PDF 문서: 작업 사본 파일을 그대로 인쇄 작업에 흘려 보낸다.
// - HWP·HWPX: 웹 화면이 인쇄 전용 DOM(#print-root)을 만든 뒤 웹뷰 자체를 인쇄한다.
//   인쇄 화면이 닫히면(onFinish) window.__dwPrintDone()을 불러 그 DOM을 거두게 한다.
class PrintBridge(private val activity: MainActivity, private val webView: WebView) {
  @JavascriptInterface
  fun printPdf(path: String, title: String): Boolean {
    // 앱 전용 폴더(filesDir) 안의 파일만 인쇄한다. canonical로 심볼릭 링크 차이를 맞춘다.
    val file = runCatching { File(path).canonicalFile }.getOrNull() ?: return false
    val root = activity.filesDir.canonicalFile
    if (!file.path.startsWith(root.path + File.separator) || !file.isFile) return false
    val name = title.ifBlank { file.name }
    activity.runOnUiThread {
      try {
        manager().print(name, FileAdapter(file, name), PrintAttributes.Builder().build())
        Log.i("S0", "print pdf ${file.name} bytes=${file.length()}")
      } catch (e: Exception) {
        Log.e("S0", "print pdf failed: $e")
      }
    }
    return true
  }

  @JavascriptInterface
  fun printWebView(title: String): Boolean {
    val name = title.ifBlank { defaultDocName() }
    activity.runOnUiThread {
      try {
        val inner = webView.createPrintDocumentAdapter(name)
        manager().print(name, DoneAdapter(inner) { notifyDone() }, PrintAttributes.Builder().build())
        Log.i("S0", "print webview $name")
      } catch (e: Exception) {
        Log.e("S0", "print webview failed: $e")
        notifyDone()
      }
    }
    return true
  }

  // 진행 중인 PDF로 보내기(savePdf). 그만두기(cancelPdf)가 이것을 끊는다.
  @Volatile private var pdfCancel: CancellationSignal? = null
  // 그만두기 요청. 신호(pdfCancel)는 UI 스레드에서 늦게 만들어지므로 그 전에 온 그만두기도 여기에 남긴다.
  @Volatile private var pdfCancelRequested = false
  @Volatile private var pdfCancelRect: DoubleArray? = null
  @Volatile private var pdfCancelNote: String = ""

  // note는 웹 화면이 고른 언어로 번역한 "그만두는 중" 안내다(앱 언어는 기기 언어와 다를 수 있다).
  @JavascriptInterface
  fun setPdfCancelRect(x: Double, y: Double, w: Double, h: Double, note: String) {
    pdfCancelRect = doubleArrayOf(x, y, w, h)
    pdfCancelNote = note
  }

  // PDF를 쓰는 동안 웹뷰 렌더러가 막혀 진행 카드의 그만두기가 눌리지 않는다. 그 자리에 투명한 단추를 겹친다.
  private fun addCancelOverlay(cancel: CancellationSignal): View? {
    val r = pdfCancelRect ?: return null
    pdfCancelRect = null
    val root = activity.window.decorView as? ViewGroup ?: return null
    val d = activity.resources.displayMetrics.density
    val loc = IntArray(2).also { webView.getLocationInWindow(it) }
    val v = View(activity)
    v.contentDescription = activity.getString(android.R.string.cancel)
    v.setOnClickListener {
      pdfCancelRequested = true
      cancel.cancel()
      // 렌더러가 풀리면 웹 화면의 그만두기도 눌러 카드를 거두고 공유하지 않게 한다.
      webView.evaluateJavascript("document.querySelector('.dw-progress .pp-cancel')?.click()", null)
      it.isEnabled = false
      // 웹 화면은 PDF를 다 쓸 때까지 그대로라, 누른 것이 먹었음을 네이티브 안내로 바로 알린다.
      if (pdfCancelNote.isNotBlank()) Toast.makeText(activity, pdfCancelNote, Toast.LENGTH_LONG).show()
    }
    val lp = FrameLayout.LayoutParams((r[2] * d).toInt(), (r[3] * d).toInt())
    lp.leftMargin = loc[0] + (r[0] * d).toInt()
    lp.topMargin = loc[1] + (r[1] * d).toInt()
    root.addView(v, lp)
    return v
  }

  /**
   * 인쇄 화면 없이 웹뷰(#print-root)를 쪽 크기(wPx×hPx, 96dpi CSS px) PDF 파일로 쓴다(PDF로 보내기).
   * 파일은 files/out/<title>.pdf. 끝나면 window.__dwPdfSaved(경로 또는 null)와 __dwPrintDone()을 부른다.
   */
  @JavascriptInterface
  fun savePdf(title: String, wPx: Double, hPx: Double): Boolean {
    val name = safeName(title.ifBlank { defaultDocName() }) + ".pdf"
    val dir = File(activity.filesDir, "out").apply { mkdirs() }
    val out = File(dir, name)
    pdfCancelRequested = false
    activity.runOnUiThread {
      val started = System.currentTimeMillis()
      val cancel = CancellationSignal().also { pdfCancel = it }
      if (pdfCancelRequested) cancel.cancel()
      val overlay = addCancelOverlay(cancel)
      val dropOverlay = { overlay?.let { (it.parent as? ViewGroup)?.removeView(it) } }
      try {
        val mils = { px: Double -> (px / 96.0 * 1000.0).toInt().coerceAtLeast(100) }
        val media = PrintAttributes.MediaSize("dw", "page", mils(wPx), mils(hPx))
        val attrs = PrintAttributes.Builder()
          .setMediaSize(media)
          .setResolution(PrintAttributes.Resolution("dw", "pdf", 600, 600))
          .setMinMargins(PrintAttributes.Margins.NO_MARGINS)
          .setColorMode(PrintAttributes.COLOR_MODE_COLOR)
          .build()
        PdfExport.write(webView.createPrintDocumentAdapter(name), attrs, out, cancel) { done, err ->
          pdfCancel = null
          dropOverlay()
          // 웹뷰 인쇄 어댑터가 취소 신호를 보지 않고 끝까지 쓸 수 있다. 그만뒀으면 다 쓴 파일도 버린다.
          val cancelled = cancel.isCanceled || pdfCancelRequested
          val ok = done && !cancelled
          Log.i("S0", "pdf export ok=$ok cancelled=$cancelled bytes=${out.length()} ms=${System.currentTimeMillis() - started} err=$err")
          if (!ok) out.delete()
          val arg = if (ok) JSONObject.quote(out.path) else "null"
          webView.evaluateJavascript("window.__dwPdfSaved && window.__dwPdfSaved($arg)", null)
          notifyDone()
        }
      } catch (e: Throwable) {
        // 숨은 생성자를 막는 기기 등: 웹 화면이 정직하게 알린다.
        pdfCancel = null
        dropOverlay()
        Log.e("S0", "pdf export failed: $e")
        webView.evaluateJavascript("window.__dwPdfSaved && window.__dwPdfSaved(null)", null)
        notifyDone()
      }
    }
    return true
  }

  @JavascriptInterface
  fun cancelPdf() {
    pdfCancelRequested = true
    pdfCancel?.cancel()
  }

  // 제목이 비었을 때 시스템 인쇄 화면·PDF 파일 이름에 쓰는 기본값.
  // 시스템 언어로 고른 strings.xml의 default_doc_name을 그대로 쓴다.
  private fun defaultDocName() = activity.getString(R.string.default_doc_name)

  private fun safeName(s: String) = s.replace(Regex("[\\\\/:*?\"<>|\\u0000-\\u001f]"), "_").take(120)

  private fun manager() = activity.getSystemService(Context.PRINT_SERVICE) as PrintManager

  private fun notifyDone() {
    activity.runOnUiThread { webView.evaluateJavascript("window.__dwPrintDone && window.__dwPrintDone()", null) }
  }
}

// 웹뷰 인쇄 어댑터를 감싸 인쇄 화면이 끝났을 때(인쇄·저장·취소 모두) 알려 준다.
private class DoneAdapter(private val inner: PrintDocumentAdapter, private val done: () -> Unit) : PrintDocumentAdapter() {
  override fun onStart() = inner.onStart()
  override fun onLayout(old: PrintAttributes?, new: PrintAttributes, cancel: CancellationSignal?, cb: LayoutResultCallback, extras: Bundle?) =
    inner.onLayout(old, new, cancel, cb, extras)
  override fun onWrite(pages: Array<out PageRange>, dest: ParcelFileDescriptor, cancel: CancellationSignal?, cb: WriteResultCallback) =
    inner.onWrite(pages, dest, cancel, cb)
  override fun onFinish() {
    inner.onFinish()
    done()
  }
}

// PDF 파일을 그대로 인쇄 작업으로 넘긴다. 쪽 수는 인쇄 화면이 PDF를 읽어 스스로 센다.
private class FileAdapter(private val file: File, private val name: String) : PrintDocumentAdapter() {
  override fun onLayout(old: PrintAttributes?, new: PrintAttributes, cancel: CancellationSignal?, cb: LayoutResultCallback, extras: Bundle?) {
    if (cancel?.isCanceled == true) { cb.onLayoutCancelled(); return }
    val info = PrintDocumentInfo.Builder(name)
      .setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT)
      .setPageCount(PrintDocumentInfo.PAGE_COUNT_UNKNOWN)
      .build()
    cb.onLayoutFinished(info, old == null)
  }

  override fun onWrite(pages: Array<out PageRange>, dest: ParcelFileDescriptor, cancel: CancellationSignal?, cb: WriteResultCallback) {
    // 큰 PDF도 UI 스레드를 막지 않도록 따로 복사하고, 결과는 UI 스레드에서 알린다.
    val main = Handler(Looper.getMainLooper())
    Thread {
      try {
        FileInputStream(file).use { input ->
          FileOutputStream(dest.fileDescriptor).use { out ->
            val buf = ByteArray(64 * 1024)
            while (true) {
              if (cancel?.isCanceled == true) { main.post { cb.onWriteCancelled() }; return@Thread }
              val n = input.read(buf)
              if (n < 0) break
              out.write(buf, 0, n)
            }
          }
        }
        main.post { cb.onWriteFinished(arrayOf(PageRange.ALL_PAGES)) }
      } catch (e: Exception) {
        Log.e("S0", "print pdf write failed: $e")
        main.post { cb.onWriteFailed(e.message) }
      }
    }.start()
  }
}
