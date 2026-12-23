# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile
# 웹 화면이 상태 표시줄 글자색을 바꾸는 인터페이스(MainActivity.SystemBars)
-keep class io.rchemist.doorwest.SystemBars {
  @android.webkit.JavascriptInterface public <methods>;
}
# 웹 화면이 파일을 다른 앱으로 보내는 인터페이스(MainActivity.ShareBridge)
-keep class io.rchemist.doorwest.ShareBridge {
  @android.webkit.JavascriptInterface public <methods>;
}
# 웹 화면이 OS 인쇄 화면을 띄우는 인터페이스(PrintBridge)
-keep class io.rchemist.doorwest.PrintBridge {
  @android.webkit.JavascriptInterface public <methods>;
}
# 웹 화면이 스토어 별점 창을 부탁하는 인터페이스(ReviewBridge)
-keep class io.rchemist.doorwest.ReviewBridge {
  @android.webkit.JavascriptInterface public <methods>;
}
# 웹 화면이 자체 촬영을 여는 인터페이스(CameraBridge). native <methods>는 Rust 탐지 JNI
# (nativeDetect) 이름이 R8 줄임에서 바뀌어 링크가 깨지지 않게 남긴다.
-keep class io.rchemist.doorwest.CameraBridge {
  @android.webkit.JavascriptInterface public <methods>;
  native <methods>;
}
# CameraX(자체 촬영, CameraBridge.kt): AGP 9 R8 full mode가 CameraX 내부 반사를 줄이면
# 릴리스에서만 죽는다(Handoff 함정, ML Kit 0.2.4 사례와 같은 맥락). 라이브러리 consumer 규칙만으로
# 부족해 전체를 남긴다.
-keep class androidx.camera.core.** { *; }
-keep class androidx.camera.camera2.** { *; }
-keep class androidx.camera.lifecycle.** { *; }
-keep class androidx.camera.view.** { *; }
# ML Kit(문서 스캐너·글자 인식): AGP 9의 R8 full mode가 내부 클래스를 줄이면 릴리스에서
# GmsDocumentScanning.getClient가 NPE로 죽어 스캐너가 안 뜬다(Mi 8 0.2.4 빌드 20에서 확인).
-keep class com.google.mlkit.** { *; }
-keep class com.google.android.gms.internal.mlkit_vision_document_scanner.** { *; }
-keep class com.google.android.gms.internal.mlkit_vision_common.** { *; }
-keep class com.google.android.gms.internal.mlkit_vision_text_common.** { *; }
