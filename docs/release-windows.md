# Windows 설치 파일

`apps/desktop`의 Windows 배포본은 NSIS 설치 파일 하나(x64, 사용자별 설치)입니다. 코드 서명은 하지 않습니다. 받는 사람을 위한 설치 안내는 [README](../README.md#windows에서-설치하기)에 있습니다.

## 빌드

Windows PC에서 `apps/desktop`에서 실행합니다(Node, pnpm, Rust MSVC 필요).

```powershell
pnpm install
powershell -ExecutionPolicy Bypass -File scripts\windows_release.ps1
```

- LibreOffice 26.8.3 x64 공식 MSI를 내려받아 SHA-256을 확인하고 `msiexec /a`로 풀어 담습니다(빌드 PC에 설치하지 않음). 캐시는 `%LOCALAPPDATA%\doorwest-lo`(`DOORWEST_LO_CACHE`로 바꿈). 이미 푼 폴더가 있으면 `-LibreOffice <폴더>`.
- 담는 사본에서 도움말, 한국어·영어가 아닌 맞춤법 사전(`share\extensions\dict-*`)과 화면 번역(`program\resource\*`, 공용 `common`은 둠)을 뺍니다. 기대한 폴더가 없으면 빌드가 실패합니다. 원본 LibreOffice 폴더는 바꾸지 않습니다.
- 고쳐 빌드한 LibreOffice를 담을 때는 `-LibreOffice`로 주고, 그 폴더의 `doorwest-patch\`에 `SOURCE.md`(원본 태그, 고친 소스 주소·커밋, 빌드 방법)를 둡니다. 설치본의 `licenses\LibreOffice\SOURCE.txt`에 그대로 적힙니다(MPL-2.0). 고친 소스는 [우리 포크](https://github.com/rchemist/libreoffice-core)에 있고, 빌드는 그 커밋을 받아 씁니다.
- `-NoEngine`은 LibreOffice 없이, `-DebugBuild`는 debug 빌드로 만듭니다(설치 확인용).
- GitHub에서 만들기 전에 Mac에서 먼저 컴파일해 봅니다(`apps/desktop/src-tauri`에서 `cargo xwin check --target x86_64-pc-windows-msvc --lib --tests`, LLVM의 `clang-cl`·`llvm-rc` 필요). Windows에만 있는 코드의 실수는 Mac 시험에 드러나지 않습니다.
- 결과는 저장소의 `build\windows\DoorWest_<버전>_x64-setup.exe`이고, 크기·SHA-256·서명 상태를 찍습니다.

## 설치 결과

| 항목 | 내용 |
|------|------|
| 설치 폴더 | `%LOCALAPPDATA%\Programs\DoorWest`(관리자 권한 없음, `/D=`로 바꿈). 앱 이름은 도어웨스트 |
| 문서 엔진 | `<설치>\LibreOffice\program` |
| 라이선스 | `<설치>\licenses\` (도움말 > 오픈소스 라이선스) |
| WebView2 | 없으면 설치 파일에 든 부트스트래퍼가 내려받아 설치 |
| 앱 자료 | `%APPDATA%\io.rchemist.doorwest`(최근 목록·버전) |

## 파일 연결

`src-tauri/windows/hooks.nsh`가 HKCU에 적습니다. hwp·hwpx·pdf·doc(x)·xls(x)·ppt(x)·odt·ods·odp를 "연결 프로그램"과 설정 > 기본 앱에 올리고, **기본 앱이 없는 hwp·hwpx만** 맡습니다. 다른 앱의 기본 지정은 덮어쓰지 않습니다. Windows는 앱이 기본 앱을 바꿀 수 없어, 홈 화면과 소개 창의 단추가 설정 > 기본 앱(DoorWest)을 엽니다.

## 제거

설정 > 앱에서 제거합니다. 설치 폴더와 위의 레지스트리만 지우며 사용자의 문서는 건드리지 않습니다. 앱 자료(버전 기록 포함)는 제거 화면에서 "데이터 삭제"를 고를 때만 지웁니다.

## 실행 중일 때·갱신

설치·제거 프로그램은 실행 중인 앱을 끝내지 않습니다. 대화형에서는 저장하고 닫은 뒤 다시 시도하라고 묻고, `/S`에서는 종료 코드 2로 그만둡니다. 앱 안 업데이트(`/P /UPDATE`)는 앱이 스스로 끝나는 중에 시작하므로 15초까지 기다린 뒤, 그래도 쓰고 있으면 같은 물음을 띄웁니다. 갱신 표시 없는 `/P`는 템플릿이 먼저 띄우는 제거 프로그램이 그만두므로 "제거할 수 없음" 창이 뜬 채 기다립니다(앱은 끝내지 않습니다). 확인하는 것은 설치 폴더의 `doorwest-desktop.exe`뿐입니다(MCP 중계 `--mcp-stdio`도 같은 exe라 연결한 AI 앱도 닫아야 합니다).

갱신 설치는 앞선 설치 폴더를 이어 씁니다. 설치 템플릿은 Tauri CLI 2.13.0의 것을 고친 `src-tauri/windows/installer.nsi`이므로 `@tauri-apps/cli`를 올릴 때 다시 맞춥니다.

## 설치 실패(파일을 쓰지 못할 때)

파일 하나라도 쓰지 못하면 설치 프로그램은 멈추고 종료 코드 2로 끝납니다(대화형·`/P`는 안내 창, `/S`는 창 없음). 첫 실패 경로는 `%TEMP%\DoorWest-install.log`에 남습니다. 새 설치는 쓴 것을 지우고(막은 프로그램이 잡고 있으면 남을 수 있고 안내에 적습니다), 갱신은 앞선 설치를 `*.dwold`로 비켜 두었다가 되돌립니다. 설치 직후처럼 보안 프로그램이 `LibreOffice` 폴더를 잠시 잡고 있으면 비켜 두기를 2분까지 다시 해 봅니다. 설치 프로그램 자체가 강제 종료되면 안내할 수 없습니다. 갱신 중이었다면 다음 실행이 `dw-updating` 표시를 보고 먼저 되돌립니다. 표시 없이 남은 `*.dwold`는 끝난 갱신이 지우다 만 것이라 지우고 진행하며, 지울 수 없으면 아무것도 바꾸지 않고 종료 코드 2로 멈춥니다.

서명하지 않은 설치 파일은 회사 보안 프로그램이 실행이나 일부 파일 쓰기를 막을 수 있습니다. 이때는 보안 프로그램에 설치 폴더를 예외로 등록해야 합니다.
