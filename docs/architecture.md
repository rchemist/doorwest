# 도어웨스트 구조

메일과 메신저로 받은 문서를 열고, 고치고, 받은 형식 그대로 저장해 다시 보내는 앱입니다.

## 원칙

- **무료:** 광고, 유료 기능, 추적이 없습니다.
- **서버 없음:** 문서 처리는 기기 안에서 끝납니다.
- **로컬 우선:** 문서는 사용자가 보낼 때만 기기 밖으로 나갑니다. AI에 보낼 때는 보낼 내용을 먼저 보여 줍니다.
- **받은 형식 유지:** HWP는 HWP로, DOCX는 DOCX로 저장합니다. 문서 형식끼리 바꾸지 않으며, PDF로 내보내기만 지원합니다.

## 앱

모바일과 데스크톱은 조작 방식이 달라 화면 코드를 나눴습니다. 둘 다 [Tauri 2](https://tauri.app/)이고, 화면은 TypeScript, 네이티브 쪽은 Rust입니다.

| 폴더 | 내용 |
|---|---|
| `apps/mobile/src` | 모바일 화면. 서류 칸 채우기, 서명·도장, 종이 스캔, 읽기 모드 |
| `apps/mobile/src-tauri` | 문서 사본 관리, 스캔 사진 보정, iOS 연동 |
| `apps/mobile/src-tauri/gen/android` | Android 연동(Kotlin). 공유·연결 프로그램으로 열기, 카메라, 인쇄 |
| `apps/desktop/src` | 데스크톱 화면. 탭, 메뉴, 리본, AI 패널 |
| `apps/desktop/src-tauri/src/engine` | LibreOffice를 별도 프로세스로 띄워 Office 문서를 그리고 고칩니다 |
| `apps/desktop/src-tauri/src/mcp` | 열린 문서를 AI 도구가 다루게 하는 로컬 MCP 서버 |
| `apps/desktop/src-tauri/src/agent` | 사용자가 설치한 AI 명령줄 도구를 실행하고 대화를 잇습니다 |
| `crates/dw-pptx` | 모바일의 PPTX 엔진. WebAssembly로 빌드합니다 |

## 문서 엔진

| 형식 | 모바일 | 데스크톱 |
|---|---|---|
| HWP·HWPX | rhwp(WebAssembly) | rhwp-studio를 앱 안에 띄워 편집 |
| PDF | PDF.js로 보기, pdf-lib로 저장 | 아직 열지 못합니다. PDF로 내보내기만 됩니다 |
| DOCX | docx-preview | LibreOffice |
| XLSX | SheetJS | LibreOffice |
| PPTX | `dw-pptx` | LibreOffice |

### rhwp

HWP 엔진은 [rhwp](https://github.com/edwardkim/rhwp)의 [포크](https://github.com/rchemist/rhwp)(`doorwest` 브랜치)에서 빌드해 `vendor/` 폴더에 넣습니다. HWP 해석과 조판의 결함은 앱 코드로 우회하지 않고 포크에서 고칩니다. 여러 제품에 쓸모 있는 수정은 원본에도 제안합니다.

| 빌드 결과 | 포크 커밋 |
|---|---|
| `apps/mobile/vendor/rhwp-core` | `c059cece5e`(v0.9.3 기반) |
| `apps/desktop/vendor/rhwp-studio`, `rhwp-editor` | `c059cece5e`(v0.9.3 기반) |

rhwp-studio는 다음처럼 빌드합니다. 외부 글꼴 내려받기와 서비스 워커를 끄고, 앱의 하위 경로에서 열리게 합니다.

```sh
RHWP_WITHOUT_AI=1 RHWP_DISABLE_EXTERNAL_WEBFONTS=1 RHWP_WITHOUT_PWA=1 npm run build -- --base=./
```

### LibreOffice

데스크톱은 LibreOfficeKit으로 문서를 그립니다. 앱과 다른 프로세스에서 돌기 때문에 엔진이 멈춰도 앱은 살아 있습니다. 일부 라이브러리는 [포크](https://github.com/rchemist/libreoffice-core)에서 고쳐 빌드해 바꿉니다. Windows용은 스프레드시트 화면이 그려지지 않는 문제를 고친 `sclo.dll`, PPTX로 저장해도 되돌리기 기록이 바뀌지 않게 고친 `sdlo.dll`, XLSX 저장 때 한글 셀의 글꼴 이름을 지키는 `scfiltlo.dll`을 바꿉니다. 빌드 방법은 [`apps/desktop/engine/windows`](../apps/desktop/engine/windows/SOURCE.md)에 있습니다. macOS용은 PPTX 저장을 똑같이 고친 `libsdlo.dylib`과 XLSX 저장 때 한글 셀의 글꼴 이름을 지키는 `libscfiltlo.dylib`을 바꿉니다([`apps/desktop/engine/macos`](../apps/desktop/engine/macos/SOURCE.md)).

## AI

- **모바일:** 사용자가 넣은 API 키로 고른 서비스를 직접 부릅니다. 키는 Android Keystore와 iOS Keychain에 보관합니다.
- **데스크톱:** 사용자가 설치하고 로그인한 명령줄 도구를 실행합니다. 앱은 그 도구에 문서를 읽고 고치는 기능을 MCP로 내줍니다. MCP 서버는 `127.0.0.1`에서만 열리고 토큰이 있어야 연결됩니다.

## 라이선스와 상표

이 저장소는 MIT입니다. 함께 쓰는 구성요소의 고지는 [NOTICE](../NOTICE)에 있습니다. 앱 이름과 화면에는 한글과컴퓨터의 상표를 쓰지 않습니다.
