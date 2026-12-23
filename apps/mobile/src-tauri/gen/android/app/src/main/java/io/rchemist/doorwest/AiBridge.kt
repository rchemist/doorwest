package io.rchemist.doorwest

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import android.webkit.JavascriptInterface
import android.webkit.WebView
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import java.security.KeyStore
import java.util.concurrent.Executors
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONArray
import org.json.JSONObject

// AI 연결의 Android 네이티브 층. 웹 쪽은 ai-client.ts이고
// iOS(ios_ai.rs)와 같은 규칙을 Kotlin으로 옮긴 판이다.
//
// 웹은 window.DoorWestAi.aiXxx(id, …)로 부르고(받아들이면 곧바로 true), 결과는 id가
// 붙어 window.__dwAi(id, 결과 JSON 리터럴)로 정확히 한 번 온다. JSON은 문자열이 아니라
// 리터럴로 주입하므로 웹은 한 번만 풀면 된다.
//
// 키는 Android Keystore의 AES-GCM 키로 감싸 앱 전용 SharedPreferences에 둔다. 주소·형식·
// 모델·키를 한 묶음으로 저장하고 aiModels·aiChat은 저장된 base로만 보낸다. JS는 요청에
// 주소를 못 넣고, aiConfig가 돌려주는 건 hasKey 한 조각뿐이다(키가 JS로 다시 나가지 않는다).
// http는 호스트가 사설망·자기 자신일 때만 판정 함수가 통과시키고, 그 밖은 요청 자체를
// 만들지 않는다. 로그에 키·본문을 남기지 않는다(글자 수·상태 코드만).
class AiBridge(private val activity: MainActivity, private val webView: WebView) {

  companion object {
    private const val PREFS = "ai"
    // 저장 묶음(주소·형식·모델 — 키 제외)과 감싼 키(IV+AES-GCM 암호문의 Base64).
    private const val K_BUNDLE = "bundle"
    private const val K_KEY_ENC = "key.enc"
    private const val KEY_ALIAS = "doorwest-ai-key"
    private const val CONNECT_TIMEOUT_MS = 10_000
    private const val READ_TIMEOUT_MS = 60_000
    private const val READ_TIMEOUT_ATTACH_MS = 120_000
    private const val MAX_BODY_BYTES = 10 * 1024 * 1024
    private const val MAX_ATTACH_BYTES = 20 * 1024 * 1024
    private const val MAX_ERR_BODY_BYTES = 64 * 1024
    private const val ANTHROPIC_VERSION = "2023-06-01"
    private const val GCM_IV_BYTES = 12
  }

  // HTTP·Keystore는 UI 스레드에서 하면 안 된다. 결과에는 id가 붙으므로 끝나는 순서가
  // 어긋나도 웹은 제대로 짝을 찾는다.
  private val pool = Executors.newCachedThreadPool { r ->
    Thread(r).apply {
      name = "dw-ai"
      isDaemon = true
    }
  }
  private val keyLock = Any()

  // ── 웹이 부르는 다리(id ≤ 0만 콜백 없이 false다) ──────────────

  /** 연결 묶음 저장. key가 빈 문자열이면 저장된 키를 유지한다. */
  @JavascriptInterface
  fun aiSave(id: Int, provider: String, format: String, baseUrl: String, model: String, key: String): Boolean {
    if (id <= 0) return false
    pool.execute { post(id, doSave(provider, format, baseUrl, model, key)) }
    return true
  }

  /** 저장된 연결 상태. 없으면 config가 JSON null이다. */
  @JavascriptInterface
  fun aiConfig(id: Int): Boolean {
    if (id <= 0) return false
    pool.execute { post(id, doConfig()) }
    return true
  }

  /** 연결 끊기(묶음·키 삭제). */
  @JavascriptInterface
  fun aiClear(id: Int): Boolean {
    if (id <= 0) return false
    pool.execute { post(id, doClear()) }
    return true
  }

  /** 저장된 base·키로 모델 목록(연결 확인). */
  @JavascriptInterface
  fun aiModels(id: Int): Boolean {
    if (id <= 0) return false
    pool.execute { post(id, doModels()) }
    return true
  }

  /** 저장 없이 모델 목록 시험([연결 확인]). 주소·형식·키는 이 호출의 값만 쓰고 저장된 묶음·키는 건드리지 않는다. */
  @JavascriptInterface
  fun aiTestModels(id: Int, format: String, baseUrl: String, key: String): Boolean {
    if (id <= 0) return false
    pool.execute { post(id, doTestModels(format, baseUrl, key)) }
    return true
  }

  /** 대화 한 번. messagesJson은 문자열로 된 JSON 배열 [{role, content}]다. */
  @JavascriptInterface
  fun aiChat(id: Int, system: String, messagesJson: String, maxTokens: Int): Boolean {
    if (id <= 0) return false
    pool.execute { post(id, doChat(system, messagesJson, maxTokens)) }
    return true
  }

  /** 파일 딸린 대화 한 번. attachmentJson은 {"path", "name"} 한 조각이고
   *  파일은 앱 저장소 안에서 네이티브가 직접 읽는다. 첨부 없으면 aiChat을 쓴다. */
  @JavascriptInterface
  fun aiChatFile(id: Int, system: String, messagesJson: String, maxTokens: Int, attachmentJson: String): Boolean {
    if (id <= 0) return false
    pool.execute { post(id, doChatFile(system, messagesJson, maxTokens, attachmentJson)) }
    return true
  }

  // ── 결과 배달 ───────────────────────────────────────────

  /** 결과를 웹 화면으로. JSON을 리터럴로 주입한다 — org.json이 따옴표·제어 문자를 벗어나지 않게 쓰므로 안전하다. */
  private fun post(id: Int, result: JSONObject) {
    activity.runOnUiThread {
      try {
        webView.evaluateJavascript("window.__dwAi&&window.__dwAi($id,$result)", null)
      } catch (e: Exception) {
        Log.e("S0", "ai callback failed: ${e.javaClass.simpleName}")
      }
    }
  }

  /** 오류 봉투. status는 http 오류만 동봉한다. */
  private fun errObj(kind: String, status: Int? = null): JSONObject {
    val e = JSONObject().put("kind", kind)
    if (status != null) e.put("status", status)
    return JSONObject().put("ok", false).put("error", e)
  }

  /** 이미 분류된 HTTP 오류를 담는 표시. 본문·주소·키는 담지 않는다. */
  private class AiHttpException(val kind: String, val status: Int?) : Exception()

  /** 분류: 401·403 auth, 429 rate, 그 밖 http(+status). */
  private fun httpFail(status: Int): AiHttpException {
    val kind = when (status) {
      401, 403 -> "auth"
      429 -> "rate"
      else -> "http"
    }
    return AiHttpException(kind, if (kind == "http") status else null)
  }

  // ── 명령 본체(배경 스레드에서 돈다) ─────────────────────────

  private fun doSave(provider: String, format: String, baseUrl: String, model: String, key: String): JSONObject {
    val base = normalizeBase(baseUrl) ?: return errObj("config")
    // 모델은 비어도 저장한다: [연결 확인]은 주소·키만 먼저 저장해 모델 목록을 받고,
    // 고른 모델은 그다음 저장에서 채운다. 빈 모델로 대화하면 aiChat이 config 오류를 낸다.
    if (provider.isBlank() || (format != "openai" && format != "anthropic")) {
      return errObj("config")
    }
    return try {
      val bundle = JSONObject()
        .put("provider", provider.trim())
        .put("format", format)
        .put("baseUrl", base)
        .put("model", model.trim())
      val edit = prefs().edit().putString(K_BUNDLE, bundle.toString())
      if (key.isNotBlank()) {
        // 감싸기 실패(키 저장소 문제)면 묶음을 쓰지 않는다 — 실패가 연결로 보이면 안 된다.
        edit.putString(K_KEY_ENC, encryptKey(key.trim()) ?: return errObj("config"))
      }
      edit.apply()
      Log.i(
        "S0",
        "ai saved baseLen=${base.length} modelLen=${model.trim().length} " +
          "hasKey=${key.isNotBlank() || prefs().contains(K_KEY_ENC)}"
      )
      JSONObject().put("ok", true)
    } catch (e: Exception) {
      Log.e("S0", "ai save failed: ${e.javaClass.simpleName}")
      errObj("config")
    }
  }

  private fun doConfig(): JSONObject {
    val bundle = readBundle()
    val view = if (bundle == null) {
      JSONObject.NULL
    } else {
      JSONObject()
        .put("provider", bundle.optString("provider"))
        .put("format", bundle.optString("format"))
        .put("baseUrl", bundle.optString("baseUrl"))
        .put("model", bundle.optString("model"))
        .put("hasKey", prefs().contains(K_KEY_ENC))
    }
    return JSONObject().put("ok", true).put("config", view)
  }

  private fun doClear(): JSONObject = try {
    prefs().edit().remove(K_BUNDLE).remove(K_KEY_ENC).apply()
    Log.i("S0", "ai cleared")
    JSONObject().put("ok", true)
  } catch (e: Exception) {
    Log.e("S0", "ai clear failed: ${e.javaClass.simpleName}")
    errObj("config")
  }

  private fun doModels(): JSONObject {
    val bundle = readBundle() ?: return errObj("config")
    val key = storedKey() ?: return errObj("config")
    return try {
      val (status, body) = http("GET", bundle.optString("baseUrl") + "/models", bundle.optString("format"), key, null)
      parseModels(body, status)
    } catch (e: AiHttpException) {
      errObj(e.kind, e.status)
    } catch (e: Exception) {
      Log.e("S0", "ai models failed: ${e.javaClass.simpleName}")
      errObj("network")
    }
  }

  private fun doTestModels(format: String, baseUrl: String, key: String): JSONObject {
    if (format != "openai" && format != "anthropic") return errObj("config")
    val base = normalizeBase(baseUrl) ?: return errObj("config")
    return try {
      val (status, body) = http("GET", "$base/models", format, key.trim(), null)
      parseModels(body, status)
    } catch (e: AiHttpException) {
      errObj(e.kind, e.status)
    } catch (e: Exception) {
      Log.e("S0", "ai test models failed: ${e.javaClass.simpleName}")
      errObj("network")
    }
  }

  private fun doChat(system: String, messagesJson: String, maxTokens: Int): JSONObject {
    val bundle = readBundle() ?: return errObj("config")
    val format = bundle.optString("format")
    val msgs = parseMessages(messagesJson) ?: return errObj("config")
    if (maxTokens <= 0) return errObj("config")
    val key = storedKey() ?: return errObj("config")
    val body = buildChatBody(format, bundle.optString("model"), system, msgs, maxTokens) ?: return errObj("config")
    val path = if (format == "anthropic") "/messages" else "/chat/completions"
    return try {
      val (status, reply) = http("POST", bundle.optString("baseUrl") + path, format, key, body)
      parseChat(format, reply, status)
    } catch (e: AiHttpException) {
      errObj(e.kind, e.status)
    } catch (e: Exception) {
      Log.e("S0", "ai chat failed: ${e.javaClass.simpleName}")
      errObj("network")
    }
  }

  private fun doChatFile(system: String, messagesJson: String, maxTokens: Int, attachmentJson: String): JSONObject {
    val bundle = readBundle() ?: return errObj("config")
    val format = bundle.optString("format")
    val msgs = parseMessages(messagesJson) ?: return errObj("config")
    if (maxTokens <= 0) return errObj("config")
    val key = storedKey() ?: return errObj("config")
    return try {
      val (fileName, b64) = readAttachment(attachmentJson)
      val body = buildChatBodyWithFile(format, bundle.optString("model"), system, msgs, maxTokens, fileName, b64)
        ?: return errObj("config")
      val path = if (format == "anthropic") "/messages" else "/chat/completions"
      val (status, reply) = httpAttach("POST", bundle.optString("baseUrl") + path, format, key, body)
      parseChat(format, reply, status)
    } catch (e: AiHttpException) {
      errObj(e.kind, e.status)
    } catch (e: Exception) {
      Log.e("S0", "ai chat file failed: ${e.javaClass.simpleName}")
      errObj("network")
    }
  }

  // ── 저장: 묶음은 그대로, 키는 Keystore AES-GCM으로 감싼다 ───

  private fun prefs() = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

  private fun readBundle(): JSONObject? = prefs().getString(K_BUNDLE, null)?.let {
    try {
      JSONObject(it)
    } catch (e: Exception) {
      null
    }
  }

  /** 저장된 키를 감싸 푼다. 없으면 ""(키 없이 보낸다), 감싸 풀기가 실패하면 null(config 오류). */
  private fun storedKey(): String? {
    val stored = prefs().getString(K_KEY_ENC, null) ?: return ""
    return decryptKey(stored)
  }

  /** Keystore의 AES-GCM 키(없으면 만든다). 같은 별명을 두 번 만들지 않게 한 번에 하나씩이다. */
  private fun secretKey(): SecretKey = synchronized(keyLock) {
    val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    (ks.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }
    val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
    gen.init(
      KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build()
    )
    gen.generateKey()
  }

  /** 키 문자열을 AES-GCM으로 감싸 Base64(IV+암호문)로. 실패하면 null. */
  private fun encryptKey(plain: String): String? = try {
    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    cipher.init(Cipher.ENCRYPT_MODE, secretKey())
    val sealed = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
    val out = ByteArray(cipher.iv.size + sealed.size)
    cipher.iv.copyInto(out)
    sealed.copyInto(out, cipher.iv.size)
    Base64.encodeToString(out, Base64.NO_WRAP)
  } catch (e: Exception) {
    Log.e("S0", "ai key encrypt failed: ${e.javaClass.simpleName}")
    null
  }

  /** Base64(IV+암호문)를 감싸 푼다. 실패하면 null. */
  private fun decryptKey(stored: String): String? = try {
    val raw = Base64.decode(stored, Base64.NO_WRAP)
    if (raw.size <= GCM_IV_BYTES) {
      null
    } else {
      val cipher = Cipher.getInstance("AES/GCM/NoPadding")
      cipher.init(Cipher.DECRYPT_MODE, secretKey(), GCMParameterSpec(128, raw, 0, GCM_IV_BYTES))
      String(cipher.doFinal(raw, GCM_IV_BYTES, raw.size - GCM_IV_BYTES), Charsets.UTF_8)
    }
  } catch (e: Exception) {
    Log.e("S0", "ai key decrypt failed: ${e.javaClass.simpleName}")
    null
  }

  // ── HTTP: HttpURLConnection(연결 10초·읽기 60초) ─────────

  /** HTTP 한 번. 2xx는 (상태, 본문)을 돌려주고 그 밖은 이미 분류된 AiHttpException으로
   *  던진다. 오류 답은 본문을 읽지 않는다(로그는 상태 코드뿐이다). */
  private fun http(method: String, url: String, format: String, key: String, body: String?): Pair<Int, String> {
    Log.i("S0", "ai send $method ${if (body == null) "" else "bodyLen=${body.length}"}")
    val conn = (URL(url).openConnection() as HttpURLConnection).apply {
      connectTimeout = CONNECT_TIMEOUT_MS
      readTimeout = READ_TIMEOUT_MS
      // 리다이렉트를 따르지 않는다: x-api-key는 호스트가 바뀌어도 떼지 않으므로
      // 저장된 주소 밖으로 키가 나갈 수 있다. 3xx는 http 오류로 돌아간다.
      instanceFollowRedirects = false
      requestMethod = method
      if (format == "anthropic") {
        setRequestProperty("anthropic-version", ANTHROPIC_VERSION)
        if (key.isNotEmpty()) setRequestProperty("x-api-key", key)
      } else if (key.isNotEmpty()) {
        setRequestProperty("Authorization", "Bearer $key")
      }
      if (body != null) {
        doOutput = true
        setRequestProperty("Content-Type", "application/json")
        setFixedLengthStreamingMode(body.toByteArray(Charsets.UTF_8).size)
      }
    }
    try {
      // 본문은 응답 코드를 읽기 전에 써야 한다(안 쓰면 0바이트 POST가 되어 대화·첨부가 실패한다).
      if (body != null) conn.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
      val status = conn.responseCode
      if (status !in 200..299) {
        Log.i("S0", "ai http status=$status")
        throw httpFail(status)
      }
      Log.i("S0", "ai resp status=$status")
      return status to readCapped(conn.inputStream, status)
    } catch (e: AiHttpException) {
      throw e
    } catch (e: IOException) {
      throw AiHttpException("network", null)
    } finally {
      conn.disconnect()
    }
  }

  /** 첨부 호출용 HTTP 한 번. 읽기 120초, 오류는 첨부 전용 종류로 나눈다.
   *  올리는 도중·받는 도중 끊기면 network 그대로다. */
  private fun httpAttach(method: String, url: String, format: String, key: String, body: String?): Pair<Int, String> {
    Log.i("S0", "ai send $method ${if (body == null) "" else "bodyLen=${body.length}"}")
    val conn = (URL(url).openConnection() as HttpURLConnection).apply {
      connectTimeout = CONNECT_TIMEOUT_MS
      readTimeout = READ_TIMEOUT_ATTACH_MS
      instanceFollowRedirects = false
      requestMethod = method
      if (format == "anthropic") {
        setRequestProperty("anthropic-version", ANTHROPIC_VERSION)
        if (key.isNotEmpty()) setRequestProperty("x-api-key", key)
      } else if (key.isNotEmpty()) {
        setRequestProperty("Authorization", "Bearer $key")
      }
      if (body != null) {
        doOutput = true
        setRequestProperty("Content-Type", "application/json")
        setFixedLengthStreamingMode(body.toByteArray(Charsets.UTF_8).size)
      }
    }
    try {
      // 본문은 응답 코드를 읽기 전에 써야 한다(안 쓰면 0바이트 POST가 되어 대화·첨부가 실패한다).
      if (body != null) conn.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
      val status = conn.responseCode
      if (status !in 200..299) {
        Log.i("S0", "ai http status=$status")
        throw classifyFileError(status, readErrBody(conn))
      }
      Log.i("S0", "ai resp status=$status")
      return status to readCapped(conn.inputStream, status)
    } catch (e: AiHttpException) {
      throw e
    } catch (e: IOException) {
      throw AiHttpException("network", null)
    } finally {
      conn.disconnect()
    }
  }

  /** 오류 답을 분류용으로만 읽는다(64KB까지). 로그에는 남기지 않는다. */
  private fun readErrBody(conn: HttpURLConnection): String {
    return try {
      val ins = conn.errorStream ?: return ""
      val out = ByteArrayOutputStream()
      val buf = ByteArray(16 * 1024)
      var total = 0
      ins.use {
        while (true) {
          val n = it.read(buf)
          if (n < 0) break
          total += n
          if (total > MAX_ERR_BODY_BYTES) break
          out.write(buf, 0, n)
        }
      }
      out.toString("UTF-8")
    } catch (e: Exception) {
      ""
    }
  }

  /** 첨부 호출의 HTTP 오류 나누기(ios_ai.rs classify_file_error와 같은 규칙).
   *  첨부 호출에서만 쓴다 — 첨부 없는 호출의 400은 그대로 http다. */
  private fun classifyFileError(status: Int, errBody: String): AiHttpException {
    if (status == 413) return AiHttpException("file_too_big", null)
    val lower = errBody.lowercase()
    if (lower.contains("too large") || lower.contains("too many pages")) {
      return AiHttpException("file_too_big", null)
    }
    if (status == 400 || status == 415 || status == 422) {
      val fileWord = lower.split(Regex("[^a-z0-9]+")).any {
        it == "file" || it == "document" || it == "pdf" || it == "image" || it == "multimodal" || it == "unsupported"
      }
      if (fileWord || lower.contains("content type") || lower.contains("content-type")) {
        return AiHttpException("file_unsupported", null)
      }
    }
    return httpFail(status)
  }

  /** 첨부 PDF를 읽어 (보낼 파일 이름, base64)으로 돌려준다. 앱 저장소(filesDir)
   *  바깥은 config, 20MB 초과는 올리지 않고 file_too_big이다. 키·바이트는 로그에 남기지
   *  않는다(크기만). */
  private fun readAttachment(attachmentJson: String): Pair<String, String> {
    val o = try {
      JSONObject(attachmentJson)
    } catch (e: Exception) {
      throw AiHttpException("config", null)
    }
    val path = o.optString("path").trim()
    val name = o.optString("name").trim()
    if (path.isEmpty() || name.isEmpty()) throw AiHttpException("config", null)
    if (!name.lowercase().endsWith(".pdf") || !path.lowercase().endsWith(".pdf")) throw AiHttpException("config", null)
    val root = try {
      activity.filesDir.canonicalPath
    } catch (e: Exception) {
      throw AiHttpException("config", null)
    }
    val file = try {
      java.io.File(path).canonicalFile
    } catch (e: Exception) {
      throw AiHttpException("config", null)
    }
    if (!file.canonicalPath.startsWith(root + java.io.File.separator) || !file.isFile) throw AiHttpException("config", null)
    if (file.length() > MAX_ATTACH_BYTES) {
      Log.i("S0", "ai attach too big bytes=${file.length()}")
      throw AiHttpException("file_too_big", null)
    }
    val bytes = try {
      file.inputStream().use { ins ->
        val out = ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        var total = 0L
        while (true) {
          val n = ins.read(buf)
          if (n < 0) break
          total += n
          if (total > MAX_ATTACH_BYTES) {
            Log.i("S0", "ai attach too big bytes=$total")
            throw AiHttpException("file_too_big", null)
          }
          out.write(buf, 0, n)
        }
        out.toByteArray()
      }
    } catch (e: AiHttpException) {
      throw e
    } catch (e: Exception) {
      throw AiHttpException("config", null)
    }
    val shown = java.io.File(name).name.ifEmpty { throw AiHttpException("config", null) }
    Log.i("S0", "ai attach bytes=${bytes.size}")
    return shown to Base64.encodeToString(bytes, Base64.NO_WRAP)
  }

  /** 답 본문을 한도(10MB) 안에서만 읽는다. 넘으면 http(+status)다. */
  private fun readCapped(ins: InputStream, status: Int): String {
    val out = ByteArrayOutputStream()
    val buf = ByteArray(16 * 1024)
    var total = 0
    ins.use {
      while (true) {
        val n = it.read(buf)
        if (n < 0) break
        total += n
        if (total > MAX_BODY_BYTES) throw AiHttpException("http", status)
        out.write(buf, 0, n)
      }
    }
    return out.toString("UTF-8")
  }

  // ── 순수 규칙(ios_ai.rs와 같은 판정 — 이름 풀이 없이 글자만 본다) ──

  /** 저장 주소 정규화. scheme은 http·https만, http는 사설 호스트만, userinfo·
   *  query·fragment는 불허. 끝 슬래시·호스트 끝 마침표를 정리한다. 어긋나면 null(config). */
  private fun normalizeBase(raw: String): String? {
    val s = raw.trim()
    if (s.isEmpty()) return null
    val uri = try {
      URI(s)
    } catch (e: Exception) {
      return null
    }
    val scheme = uri.scheme?.lowercase() ?: return null
    // https만 받는다(평문 http는 받지 않는다).
    if (scheme != "https") return null
    val host = uri.host?.lowercase()?.trimEnd('.') ?: return null
    if (host.isEmpty()) return null
    if (!uri.userInfo.isNullOrEmpty() || !uri.rawQuery.isNullOrEmpty() || !uri.rawFragment.isNullOrEmpty()) return null
    val port = if (uri.port != -1) ":${uri.port}" else ""
    val hostPart = if (host.contains(':')) "[$host]" else host
    var out = "$scheme://$hostPart$port${uri.rawPath ?: ""}"
    while (out.endsWith("/")) out = out.substring(0, out.length - 1)
    return out
  }

  /** [{role, content}] 문자열을 풀어 짝으로. JSON이 아니거나 키가 없으면 null(config). */
  private fun parseMessages(messagesJson: String): List<Pair<String, String>>? = try {
    val arr = JSONArray(messagesJson)
    val out = ArrayList<Pair<String, String>>(arr.length())
    for (i in 0 until arr.length()) {
      val o = arr.getJSONObject(i)
      out.add(o.getString("role") to o.getString("content"))
    }
    out
  } catch (e: Exception) {
    null
  }

  /** 형식별로 대화 본문. system은 openai는 맨 앞 role:"system"으로, anthropic은
   *  본문 맨 위 system 필드로. 빈 system은 아예 뺀다. 어긋나면 null(config). */
  private fun buildChatBody(
    format: String,
    model: String,
    system: String,
    msgs: List<Pair<String, String>>,
    maxTokens: Int
  ): String? {
    val model = model.trim()
    if (model.isEmpty() || (format != "openai" && format != "anthropic")) return null
    if (msgs.isEmpty() || msgs.any { it.first != "user" && it.first != "assistant" }) return null
    val sys = system.trim()
    val arr = JSONArray()
    if (format == "openai") {
      if (sys.isNotEmpty()) arr.put(JSONObject().put("role", "system").put("content", sys))
    }
    for ((role, content) in msgs) arr.put(JSONObject().put("role", role).put("content", content))
    return if (format == "openai") {
      JSONObject().put("model", model).put("messages", arr).put("max_tokens", maxTokens).toString()
    } else {
      val o = JSONObject().put("model", model).put("max_tokens", maxTokens).put("messages", arr)
      if (sys.isNotEmpty()) o.put("system", sys)
      o.toString()
    }
  }

  /** 첨부 딸린 대화 본문(ios_ai.rs와 같은 규칙). 첨부는 마지막
   *  사용자 메시지에 붙는다: anthropic은 [{type:"document", source:{type:"base64",
   *  media_type:"application/pdf", data}}, {type:"text", text}], openai는
   *  [{type:"file", file:{filename, file_data:"data:application/pdf;base64,..."}},
   *  {type:"text", text}]. 어긋나면 null(config). */
  private fun buildChatBodyWithFile(
    format: String,
    model: String,
    system: String,
    msgs: List<Pair<String, String>>,
    maxTokens: Int,
    fileName: String,
    b64: String
  ): String? {
    val model = model.trim()
    if (model.isEmpty() || (format != "openai" && format != "anthropic")) return null
    if (msgs.isEmpty() || msgs.any { it.first != "user" && it.first != "assistant" }) return null
    if (fileName.trim().isEmpty() || b64.isEmpty()) return null
    val lastUser = msgs.indexOfLast { it.first == "user" }
    if (lastUser < 0) return null
    val fileBlock = if (format == "anthropic") {
      JSONObject()
        .put("type", "document")
        .put("source", JSONObject()
          .put("type", "base64")
          .put("media_type", "application/pdf")
          .put("data", b64))
    } else {
      JSONObject()
        .put("type", "file")
        .put("file", JSONObject()
          .put("filename", fileName)
          .put("file_data", "data:application/pdf;base64,$b64"))
    }
    val sys = system.trim()
    val arr = JSONArray()
    if (format == "openai") {
      if (sys.isNotEmpty()) arr.put(JSONObject().put("role", "system").put("content", sys))
    }
    for ((i, pair) in msgs.withIndex()) {
      val (role, content) = pair
      if (i == lastUser) {
        arr.put(JSONObject().put("role", role).put("content", JSONArray()
          .put(fileBlock)
          .put(JSONObject().put("type", "text").put("text", content))))
      } else {
        arr.put(JSONObject().put("role", role).put("content", content))
      }
    }
    return if (format == "openai") {
      JSONObject().put("model", model).put("messages", arr).put("max_tokens", maxTokens).toString()
    } else {
      val o = JSONObject().put("model", model).put("max_tokens", maxTokens).put("messages", arr)
      if (sys.isNotEmpty()) o.put("system", sys)
      o.toString()
    }
  }

  /** 2xx 대화 답을 화면 글로: openai는 choices[0].message.content, anthropic은
   *  content[] 중 type:"text"의 text를 이어 붙인다. 모양이 어긋나면 http(+status). */
  private fun parseChat(format: String, body: String, status: Int): JSONObject = try {
    val v = JSONObject(body)
    val text = if (format == "openai") {
      val first = v.optJSONArray("choices")?.optJSONObject(0) ?: return errObj("http", status)
      when (val c = first.optJSONObject("message")?.opt("content")) {
        null -> return errObj("http", status)
        JSONObject.NULL -> ""
        is String -> c
        else -> return errObj("http", status)
      }
    } else {
      val blocks = v.optJSONArray("content") ?: return errObj("http", status)
      val sb = StringBuilder()
      for (i in 0 until blocks.length()) {
        val b = blocks.optJSONObject(i) ?: continue
        if (b.optString("type") == "text") {
          when (val t = b.opt("text")) {
            is String -> sb.append(t)
            else -> return errObj("http", status)
          }
        }
      }
      sb.toString()
    }
    Log.i("S0", "ai chat ok chars=${text.length}")
    JSONObject().put("ok", true).put("text", text)
  } catch (e: Exception) {
    errObj("http", status)
  }

  /** 모델 목록: data[].id(둘 형식 모두). 문자열 아닌 id는 걸러 내고 순서는 그대로 둔다. */
  private fun parseModels(body: String, status: Int): JSONObject = try {
    val data = JSONObject(body).optJSONArray("data") ?: return errObj("http", status)
    val ids = JSONArray()
    for (i in 0 until data.length()) {
      val id = data.optJSONObject(i)?.opt("id")
      if (id is String) ids.put(id)
    }
    Log.i("S0", "ai models ok count=${ids.length()}")
    JSONObject().put("ok", true).put("models", ids)
  } catch (e: Exception) {
    errObj("http", status)
  }
}
