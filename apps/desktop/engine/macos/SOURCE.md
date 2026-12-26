# 도어웨스트가 고친 LibreOffice 26.8.3 (macOS arm64·x86-64)

공식 배포본에서 `LibreOffice.app/Contents/Frameworks/libsdlo.dylib`(프레젠테이션·그리기 라이브러리) 하나만
바꾼 것이다. 나머지 파일은 The Document Foundation이 낸 그대로이며, 앱에 담을 때 코드 서명만 모두 바꾼다.
바꾼 `libsdlo.dylib`은 도어웨스트가 빌드했으며 The Document Foundation이 만들거나 보증한 것이 아니다.

## 원본

- 배포본: LibreOffice 26.8.3 macOS arm64·x86-64 DMG, 빌드 `082986e0cae7a351ff1aec9515dba3c453aec5c0`
- 소스: https://github.com/LibreOffice/core 의 태그 `libreoffice-26.8.3.1-macfix1`(위 배포본의 빌드). 고친
  라이브러리는 태그 `libreoffice-26.8.3.1`(커밋 `861effc5289d539f15c4c18d1ba8579ffd78728b`)에 수정을 얹어
  빌드했다. 두 태그의 차이는 macOS 글꼴 처리(`vcl`)와 아이콘이며 `sd`의 소스는 같다.

## 고친 소스

https://github.com/rchemist/libreoffice-core 의 커밋 `14f652125c02ef4144dd1ef11dc7ff7bbec9fc3b`
(브랜치 `doorwest-26.8.3` 계열).

## 고친 곳

`sd/source/filter/eppt/pptx-epptooxml.cxx`의 `PowerPointExport::ImplWritePPTXLayout`.

PPTX로 저장할 때 일부 슬라이드 배치는 임시 슬라이드를 넣었다가 지워서 쓴다. 그 삭제가 "Delete slides"로
되돌리기 기록에 남아, 저장만 해도 다시 하기가 지워지고 다음 되돌리기가 빈 슬라이드를 더했다. 임시
슬라이드를 쓰는 동안 되돌리기 기록을 끄고, 예외가 나도 되살린다. 이미 쓴 배치를 확인하는 일을 슬라이드를
넣기 전으로 옮겼다. 저장 파일의 내용은 그대로다. 파일 읽기는 고치지 않았다.

## 라이선스

LibreOffice와 이 수정은 Mozilla Public License 2.0을 따른다(https://mozilla.org/MPL/2.0/). 고친 소스는
위 포크에 공개한다. 그 밖의 고지는 배포본의 라이선스 문서에 있다.

## 빌드

도어웨스트 저장소의 `apps/desktop/engine/macos`에 스크립트가 있다. Apple silicon Mac에 Xcode,
Homebrew의 `pkg-config`, x86-64를 만들 때는 Rosetta를 두고 CPU 종류마다 실행한다. 그 밖의 도구는 받아서
작업 폴더(약 15 GB, 경로에 빈칸 없이)에 만든다.

```
apps/desktop/engine/macos/build.sh <aarch64|x86_64> <작업 폴더> <그 CPU의 공식 LibreOffice.app> [동시 작업 수]
```

`libsdlo.dylib`만 LibreOffice의 정식 빌드 규칙으로 컴파일하고 다른 라이브러리는 공식 앱의 것에 링크한다.
결과를 `~/.cache/doorwest-lo/patch/<arch>/libsdlo.dylib`에 두고 `apps/desktop/scripts/mac_libreoffice.py`의
SHA-256을 맞추면 배포 빌드가 서명 전에 바꿔 담는다. LibreOffice 버전이 바뀌면 포크에 새 태그의 브랜치를
만들고 `build.sh`의 커밋을 맞춘 뒤 다시 빌드해야 한다. 다른 버전의 배포본에 섞어 쓰면 안 된다.

## 시험

고친 엔진을 담은 `LibreOffice.app` 복사본으로 아래를 돌린다. 공식 엔진에서는 실패한다(그래서 `ignore`).

```
DOORWEST_LIBREOFFICE=<복사본>/LibreOffice.app cargo test --lib -- --ignored pptx_save_leaves_the_history_alone
```
