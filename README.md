# 도어웨스트 DoorWest

**모든 문서의 문을 엽니다.**

메일로 받은 HWP·PDF·Office 문서를 폰과 PC에서 무료로 열고, 고치고, 다시 보내는 오픈소스 앱입니다.

- 무료이고 광고가 없습니다.
- 서버가 없습니다. 문서는 사용자가 보낼 때만 기기 밖으로 나갑니다.
- 받은 형식 그대로 저장합니다.
- PDF 열기와 서명은 모바일 앱에서만 됩니다.

## 내려받기

- Android: [Google Play](https://play.google.com/store/apps/details?id=io.rchemist.doorwest)
- iPhone·iPad: [App Store](https://apps.apple.com/kr/app/id6837432419)
- Mac: [릴리스](https://github.com/rchemist/doorwest/releases)의 DMG(macOS 12 이상, Apple Silicon·Intel)
- Windows: [릴리스](https://github.com/rchemist/doorwest/releases/tag/win-v0.3.0)의 설치 파일(x64, Windows 11에서 확인). 아직 서명하지 않아 Windows나 보안 프로그램이 경고하거나 막을 수 있습니다.

소개와 자주 묻는 질문은 [rchemist.io/doorwest](https://rchemist.io/doorwest)에 있습니다.

이름은 "문(門)·서(西)"에서 왔습니다.

## 구성

| 폴더 | 내용 |
|---|---|
| `apps/mobile` | Android·iOS 앱 (Tauri 2) |
| `apps/desktop` | macOS·Windows 앱 (Tauri 2) |
| `crates/dw-pptx` | PPTX 보기 엔진 (Rust → WebAssembly) |
| `docs/architecture.md` | 구조와 문서 엔진 |

문서 엔진은 HWP·HWPX에 [rhwp](https://github.com/edwardkim/rhwp)를, 데스크톱의 DOCX·XLSX·PPTX에 [LibreOffice](https://www.libreoffice.org/)를 씁니다. rhwp는 [우리 포크](https://github.com/rchemist/rhwp)에서 빌드합니다. LibreOffice는 공식 배포본을 쓰고, Windows에서만 파일 하나(`sclo.dll`)를 [우리 포크](https://github.com/rchemist/libreoffice-core)에서 빌드해 바꿉니다.

## 개발

Node.js, pnpm, Rust가 필요합니다. 모바일 앱에는 [Tauri의 준비물](https://tauri.app/start/prerequisites/)(Android SDK, Xcode)과 `wasm32-unknown-unknown` 대상도 필요합니다.

```sh
pnpm install

# 데스크톱
cd apps/desktop
pnpm tauri dev
pnpm test

# 모바일
cd apps/mobile
pnpm tauri android dev   # 또는 pnpm tauri ios dev
```

데스크톱에서 Office 문서를 열려면 LibreOffice가 필요합니다. macOS에서는 `/Applications/LibreOffice.app`을 찾습니다. Windows 설치 파일 만들기는 [docs/release-windows.md](docs/release-windows.md)에 있습니다.

## 코드 서명 정책 (Code signing policy)

Windows 설치 파일은 아직 서명하지 않습니다. [SignPath Foundation](https://signpath.org/)의 무료 오픈소스 코드 서명을 신청할 예정이며, 승인되면 아래 방식을 따릅니다.

- **빌드:** 이 저장소와 [LibreOffice 포크](https://github.com/rchemist/libreoffice-core)의 소스로 GitHub 제공 서버에서 만듭니다([워크플로](.github/workflows/manual-windows-installer.yml)).
- **커밋·검토:** [rchemist](https://github.com/rchemist) 조직의 저장소 관리자. 외부에서 온 변경은 관리자가 검토한 뒤에만 합칩니다.
- **서명 승인:** [kunner](https://github.com/kunner). 릴리스마다 직접 승인합니다.
- **개인정보:** 앱은 사용자가 요청할 때만 다른 시스템으로 정보를 보냅니다. AI 기능을 쓰면 사용자가 고른 AI 서비스로 내용이 가고, 그 뒤의 처리는 그 서비스의 방침을 따릅니다. 설치할 때 WebView2가 없으면 Microsoft에서 내려받습니다. [개인정보처리방침](https://rchemist.io/doorwest/privacy)

*In English: Windows builds are not signed yet. We plan to apply for free code signing from the [SignPath Foundation](https://signpath.org/). Once approved, signed binaries will be built on GitHub-hosted runners from this repository and our [LibreOffice fork](https://github.com/rchemist/libreoffice-core). Committers and reviewers: maintainers of the [rchemist](https://github.com/rchemist) organization. Approver: [kunner](https://github.com/kunner), for every release. This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. AI features send content to the AI service the user chooses, under that service's own privacy policy.*

## 라이선스

[MIT](LICENSE)입니다. 함께 쓰는 구성요소의 고지는 [NOTICE](NOTICE)와 [apps/desktop/NOTICE-agent.md](apps/desktop/NOTICE-agent.md)에 있습니다.
