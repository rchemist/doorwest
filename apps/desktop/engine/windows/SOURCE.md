# 도어웨스트가 고친 LibreOffice 26.8.3 (Windows x86-64)

공식 배포본에서 `program\sclo.dll`(Calc 라이브러리) 하나만 바꾼 것이다. 나머지 파일은 The Document
Foundation이 낸 그대로다. 바꾼 `sclo.dll`은 도어웨스트가 빌드했으며 The Document Foundation이 만들거나
보증한 것이 아니다.

## 원본

- 배포본: LibreOffice 26.8.3 Windows x86-64, 빌드 `861effc5289d539f15c4c18d1ba8579ffd78728b`
- 소스: https://github.com/LibreOffice/core 의 태그 `libreoffice-26.8.3.1`, 커밋
  `861effc5289d539f15c4c18d1ba8579ffd78728b`(위 배포본의 빌드와 같다)

## 고친 소스

https://github.com/rchemist/libreoffice-core 의 브랜치 `doorwest-26.8.3`, 커밋
`e09896091589a171b45ea1112771fae329383be1`. 위 태그에 아래 수정과 포크를 알리는 README만 얹었다.

## 고친 곳

`sc/source/ui/unoobj/docuno.cxx`의 `ScModelObj::paintTile`에 한 줄을 넣었다.

LibreOfficeKit으로 시트를 그릴 때 Windows에서는 그림을 받을 장치의 크기가 정해지지 않아 1×1로 남고,
시트가 검게 나온다. 그리기 전에 타일 크기로 맞춘다. 프레젠테이션은 `SdXImpressDocument::paintTile`이
이미 스스로 맞춘다. 파일 읽기·계산·저장은 고치지 않았다.

## 라이선스

LibreOffice와 이 수정은 Mozilla Public License 2.0을 따른다(https://mozilla.org/MPL/2.0/). 고친 소스는
위 포크에 공개한다. 그 밖의 고지는 배포본의 `license.txt`, `LICENSE.html`에 있다.

## 빌드

도어웨스트 저장소의 `apps/desktop/engine/windows`에 스크립트가 있다. Windows에 Visual Studio 2022
Build Tools(C++ x64)를 두고 실행한다.

```
powershell -ExecutionPolicy Bypass -File build.ps1 -Official <공식 LibreOffice 폴더> -Out <결과 폴더>
```

`sclo.dll`만 LibreOffice의 정식 빌드 규칙으로 컴파일하고, 다른 라이브러리는 공식 DLL의 내보내기 목록으로
만든 가져오기 라이브러리에 링크한다. 그래서 LibreOffice 버전이 바뀌면 포크에 새 태그의 브랜치를 만들고 `build.ps1`의 커밋을
맞춘 뒤 다시 빌드해야 한다. 다른 버전의 배포본에 이 `sclo.dll`을 섞어 쓰면 안 된다.
