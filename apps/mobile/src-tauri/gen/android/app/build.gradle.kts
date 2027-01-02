import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// 출시 서명(업로드 키). 비밀값은 저장소 밖에 둔다.
// 찾는 순서: DOORWEST_KEY_PROPERTIES 환경 변수 → gen/android/keystore.properties(gitignore)의
// keyPropertiesPath → ~/dev/.local/doorwest/key.properties. 없으면 release는 서명하지 않고(debug는 영향 없음)
// 빌드만 진행한다.
val releaseKeyProperties: Properties? = run {
    val local = Properties().apply {
        val f = rootProject.file("keystore.properties")
        if (f.exists()) f.inputStream().use { load(it) }
    }
    val path = System.getenv("DOORWEST_KEY_PROPERTIES")
        ?: local.getProperty("keyPropertiesPath")
        ?: "${System.getProperty("user.home")}/dev/.local/doorwest/key.properties"
    val f = file(path)
    if (f.exists()) Properties().apply { f.inputStream().use { load(it) } } else null
}

android {
    compileSdk = 37
    signingConfigs {
        if (releaseKeyProperties != null) {
            create("release") {
                storeFile = file(releaseKeyProperties.getProperty("storeFile"))
                storePassword = releaseKeyProperties.getProperty("storePassword")
                keyAlias = releaseKeyProperties.getProperty("keyAlias")
                keyPassword = releaseKeyProperties.getProperty("keyPassword")
            }
        }
    }
    namespace = "io.rchemist.doorwest"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "io.rchemist.doorwest"
        minSdk = 24
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (releaseKeyProperties != null) {
                signingConfig = signingConfigs.getByName("release")
            }
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    // 앱 안 별점 요청(ReviewBridge.kt). Play Core SDK 이용약관.
    implementation("com.google.android.play:review:2.0.2")
    // 앱 내 업데이트(UpdateBridge.kt). Play Core SDK 이용약관.
    implementation("com.google.android.play:app-update:2.1.0")
    // 종이 스캔(ScanBridge.kt). Google Play 서비스가 스캐너를 내려받아 처리한다.
    implementation("com.google.android.gms:play-services-mlkit-document-scanner:16.0.0")
    // 쪽 글자 인식(ScanBridge.kt). 한국어 모델은 Google Play 서비스가 기기 안으로 내려받고 기기 안에서만 처리한다.
    implementation("com.google.android.gms:play-services-mlkit-text-recognition-korean:16.0.2")
    // 자체 촬영(F11c, CameraBridge.kt): CameraX 미리보기·분석·촬영(Apache-2.0). stable 최신(2026-11 기준 1.6.2).
    // 라이선스 고지는 웹 쪽 파일(licenses.ts)이라 이 작업에서 못 넣었다 — 보고서에 남김.
    val camerax = "1.6.2"
    implementation("androidx.camera:camera-core:$camerax")
    implementation("androidx.camera:camera-camera2:$camerax")
    implementation("androidx.camera:camera-lifecycle:$camerax")
    implementation("androidx.camera:camera-view:$camerax")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
