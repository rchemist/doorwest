# 도어웨스트 DoorWest

**모든 문서의 문을 엽니다.**

메일로 받은 HWP·PDF·Office 문서를 폰과 PC에서 무료로 열고, 고치고, 다시 보내는 오픈소스 앱입니다.

- 무료이고 광고가 없습니다.
- 서버가 없습니다. 문서는 사용자가 보낼 때만 기기 밖으로 나갑니다.
- 받은 형식 그대로 저장합니다.

## 도어웨스트가 나은 점

| | 도어웨스트 |
|---|---|
| 비용 | 무료입니다. 광고, 유료 기능, 회원가입이 없습니다. |
| 문서 보관 | 저희 서버가 없습니다. 문서는 기기 안에서 열고 고칩니다. 사용자가 보내거나 AI 기능을 쓸 때만 밖으로 나갑니다. |
| 형식 | HWP·HWPX·DOCX·XLSX·PPTX를 고쳐 받은 형식 그대로 저장합니다. 옛 DOC·XLS·PPT는 PC에서 고쳐 새 형식으로 저장합니다. PDF는 폰과 PC에서 채우고 서명합니다. |
| 서류 작성 | 폰에서 칸을 채우고, 내 정보와 서명·도장을 넣고, 주민등록번호를 가려 보냅니다. |
| 종이 서류 | 폰 카메라로 찍어 PDF로 만들고 바로 서명합니다. |
| AI | PC에서는 쓰고 있는 Claude Code·Codex나 내 컴퓨터·회사 서버의 로컬 LLM을, 폰에서는 본인의 API 키를 연결합니다. 요금은 그 서비스의 기준을 따릅니다. 로컬 LLM은 [따로 적은 안내](docs/local-llm.md)를 봐 주세요. |
| 기기 | Android, iPhone·iPad, Mac, Windows |
| 소스 코드 | MIT 라이선스로 공개합니다. |

## 내려받기

- Android: [Google Play](https://play.google.com/store/apps/details?id=io.rchemist.doorwest)
- iPhone·iPad: [App Store](https://apps.apple.com/kr/app/id6837432419)
- Mac: [릴리스](https://github.com/rchemist/doorwest/releases)의 DMG(macOS 12 이상, Apple Silicon·Intel)
- Windows: [릴리스](https://github.com/rchemist/doorwest/releases)의 설치 파일(x64, Windows 11에서 확인). 처음 실행할 때 경고 창이 뜹니다. [설치 방법](#windows에서-설치하기)을 먼저 봐 주세요.

소개와 자주 묻는 질문은 [rchemist.io/doorwest](https://rchemist.io/doorwest)에 있습니다.

### Windows에서 설치하기

1. [릴리스](https://github.com/rchemist/doorwest/releases)에서 이름이 `DoorWest_<버전>_x64-setup.exe`인 최신 파일을 받습니다. 브라우저가 "일반적으로 다운로드되지 않는 파일"이라고 알리면 파일 옆 메뉴에서 유지를 고릅니다.
2. 받은 파일을 확인합니다. PowerShell에서 아래 명령을 실행해 나온 값이 릴리스 페이지의 SHA-256과 같으면 우리가 올린 파일 그대로입니다. 다르면 실행하지 말고 지워 주세요.

   ```powershell
   Get-FileHash "$HOME\Downloads\DoorWest_*_x64-setup.exe" -Algorithm SHA256
   ```

3. 파일을 실행합니다. "Windows의 PC 보호" 창이 뜨면 **추가 정보**를 누르고, 이어서 나오는 **실행**을 누릅니다.

   ![경고 창에서 추가 정보를 누른 뒤 실행을 누르는 순서](docs/images/windows-smartscreen.svg)

4. 안내에 따라 설치합니다. 관리자 권한은 필요 없고, 문서 엔진까지 모두 들어 있어 다른 프로그램을 설치하지 않아도 됩니다.

**경고가 뜨는 이유:** 이 설치 파일에는 게시자를 증명하는 코드 서명이 없습니다. Windows SmartScreen은 서명이 없고 내려받은 사람이 아직 적은 파일을 처음 실행할 때 이 창을 띄웁니다. 악성 코드를 찾았다는 뜻은 아닙니다. 설치 파일은 이 저장소의 소스로 GitHub 서버에서 만들며, 빌드 기록 주소를 릴리스 페이지에 적어 둡니다.

**실행 단추가 없거나 설치가 막힐 때:** Windows 11의 스마트 앱 컨트롤이나 회사 보안 프로그램은 서명 없는 파일의 실행이나 일부 파일 쓰기를 막을 수 있습니다. 회사 PC라면 보안 담당자에게 예외 등록을 요청해 주세요.

**직접 빌드하기:** 받은 파일 대신 소스에서 설치 파일을 만들 수 있습니다. 방법은 [docs/release-windows.md](docs/release-windows.md)에 있습니다.

이름은 "문(門)·서(西)"에서 왔습니다.

## 구성

| 폴더 | 내용 |
|---|---|
| `apps/mobile` | Android·iOS 앱 (Tauri 2) |
| `apps/desktop` | macOS·Windows 앱 (Tauri 2) |
| `crates/dw-pptx` | PPTX 보기 엔진 (Rust → WebAssembly) |
| `docs/architecture.md` | 구조와 문서 엔진 |

문서 엔진은 HWP·HWPX에 [rhwp](https://github.com/edwardkim/rhwp)를, 데스크톱의 DOCX·XLSX·PPTX에 [LibreOffice](https://www.libreoffice.org/)를 씁니다. rhwp는 [우리 포크](https://github.com/rchemist/rhwp)에서 빌드합니다. LibreOffice는 공식 배포본을 쓰고, 일부 파일(Windows는 `sclo.dll`, `sdlo.dll`, `scfiltlo.dll`, macOS는 `libsdlo.dylib`과 `libscfiltlo.dylib`)만 [우리 포크](https://github.com/rchemist/libreoffice-core)에서 빌드해 바꿉니다.

## 개발

Node.js, pnpm, Rust가 필요합니다. 모바일 앱에는 [Tauri의 준비물](https://tauri.app/start/prerequisites/)(Android SDK, Xcode)과 `wasm32-unknown-unknown` 대상도 필요합니다.

```sh
pnpm install

# 데스크톱
node scripts/fetch-rhwp.mjs   # crates/dw-*가 링크하는 rhwp 소스를 .deps/에 받음(`pnpm tauri …`는 알아서 받음)
cd apps/desktop
pnpm tauri dev
pnpm test

# 모바일
cd apps/mobile
pnpm tauri android dev   # 또는 pnpm tauri ios dev
```

데스크톱에서 Office 문서를 열려면 LibreOffice가 필요합니다. macOS에서는 `/Applications/LibreOffice.app`을 찾습니다. Windows 설치 파일 만들기는 [docs/release-windows.md](docs/release-windows.md)에 있습니다.

## 개인정보

앱은 사용자가 요청할 때만 문서나 입력한 내용을 다른 시스템으로 보냅니다. 새 버전이 있는지는 하루에 한 번 확인하며(PC는 GitHub, Android는 Google Play, iPhone은 App Store), 이때 문서나 개인 정보는 보내지 않으며 끌 수 있습니다. PC의 홈 화면은 템플릿 목록과 그림을, 템플릿을 고르면 그 파일을 GitHub에서 받습니다. 이때도 문서나 개인 정보는 보내지 않습니다. AI 기능을 쓰면 사용자가 고른 AI 서비스로 내용이 가고, 그 뒤의 처리는 그 서비스의 방침을 따릅니다. Windows에 설치할 때 WebView2가 없으면 Microsoft에서 내려받습니다. 자세한 내용은 [개인정보처리방침](https://rchemist.io/doorwest/privacy)에 있습니다.

## 라이선스

[MIT](LICENSE)입니다. 함께 쓰는 구성요소의 고지는 [NOTICE](NOTICE)와 [apps/desktop/NOTICE-agent.md](apps/desktop/NOTICE-agent.md)에 있습니다.
