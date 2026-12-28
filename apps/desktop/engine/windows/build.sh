# build.ps1이 Cygwin bash로 부른다: build.sh <작업 폴더(C:/…)> <동시 작업 수> <공식 LibreOffice 폴더> <포크 주소> <커밋>
# program/sclo.dll, program/sdlo.dll, program/scfiltlo.dll만 LibreOffice의 정식 빌드 규칙(gbuild)과 옵션으로 만든다.
set -e -o pipefail
exec 2>&1
WORK=$1; JOBS=$2; OFFICIAL=$(/usr/bin/cygpath -u "$3"); U=$(/usr/bin/cygpath -u "$WORK")
REPO=$4 COMMIT=$5
export PATH=$U/bin:/usr/bin:/cygdrive/c/Windows/System32:/cygdrive/c/Windows
export HOME=$U TMP=$WORK/tmp TEMP=$WORK/tmp TMPDIR=$WORK/tmp
# 한국어 Windows(코드 페이지 949)에서도 외부 라이브러리의 UTF-8 소스를 바르게 읽는다. LibreOffice 쪽은 원래 -utf-8이다.
export CL=/utf-8
chmod +x "$U/bin/make.exe"

cd "$U"
if [ ! -d src ]; then
  rm -rf src.tmp; git init -q src.tmp
  git -C src.tmp config core.autocrlf false
  git -C src.tmp fetch -q --depth 1 "$REPO" "$COMMIT"
  git -C src.tmp checkout -q --detach FETCH_HEAD
  [ "$(git -C src.tmp rev-parse HEAD)" = "$COMMIT" ]
  # 공식 소스 묶음과 같은 모양으로 둔다. .git이 있으면 LibreOffice의 빌드가 하위 저장소와 훅을 챙기려 한다.
  rm -rf src.tmp/.git
  echo 'lo_sources_ver=26.8.3.1' > src.tmp/sources.ver
  echo "$COMMIT" > src.tmp/doorwest-commit
  mv src.tmp src
fi
cd src
if [ "$(cat doorwest-commit 2>/dev/null)" != "$COMMIT" ]; then
  echo "$WORK/src is not $COMMIT; use another -Work folder"; exit 1
fi

# sc·sd·scfilt의 컴파일에 쓰이는 옵션은 공식 빌드와 같게 두고, 세 라이브러리가 쓰지 않는 것만 끈다.
if [ ! -f config_host.mk ]; then
  cat > autogen.input <<OPT
--host=x86_64-pc-cygwin
--with-visual-studio=2022
--with-vendor=DoorWest
--enable-mergelibs=more
--enable-lto
--without-java
--without-help
--without-myspell-dicts
--without-galleries
--without-doxygen
--disable-odk
--disable-cli
--disable-skia
--disable-pdfium
--disable-dependency-tracking
--disable-online-update
--with-external-tar=$WORK/tar
--with-parallelism=$JOBS
GNUMAKE=$U/bin/make.exe
PKG_CONFIG=/usr/bin/pkg-config
OPT
  ./autogen.sh
fi
make.exe -r -j"$JOBS" fetch

# 다른 LibreOffice 라이브러리는 공식 DLL에서 만든 가져오기 라이브러리로 링크하고(-o: 이미 있는 것으로 친다),
# 세 라이브러리가 헤더도 쓰지 않는 외부 라이브러리는 건너뛴다. 잘못 건너뛰면 컴파일이나 링크가 실패한다.
W=$WORK/src/workdir; L=workdir/LinkTarget/Library; mkdir -p $L
SKIP=
lib() { cp "../ilib/$1.lib" "$L/$2.lib"; SKIP="$SKIP -o $W/LinkTarget/Library/$3.exports"; }
lib mergedlo imerged mergedlo.dll
lib i18nlangtag ii18nlangtag i18nlangtag.dll
lib clewlo iclew clewlo.dll
lib orcus-parser iorcus-parser orcus-parser.dll
lib orcus iorcus orcus.dll
# 빌드 도구 svidl이 링크하는 둘은 공식 배포본에서 mergedlo.dll에 합쳐져 있다
lib mergedlo icomphelper comphelper.dll
lib mergedlo itl tllo.dll
for f in external/*/ExternalProject_*.mk external/*/ExternalPackage_*.mk; do
  n=${f##*/External}; n=${n#*_}; n=${n%.mk}
  case $n in icu|icu_ure|libxml2|libxslt) continue ;; esac
  SKIP="$SKIP -o $W/ExternalProject/$n.done -o $W/Package/$n.filelist"
done
# 화면 파일의 접근성 검사도 결과물과 상관없어 건너뛴다.
for n in $(grep -rhoE 'gb_UIConfig_UIConfig,[A-Za-z0-9_/]+' --include='UIConfig_*.mk' . | sed 's/.*,//' | sort -u); do
  SKIP="$SKIP -o $W/UIConfig/$n.a11yerrors"
done
# 헤더를 만들어 내는 스크립트는 소스에 딸린 Windows용 CPython으로 돌린다.
if [ ! -f ../python/tools/python.exe ]; then
  unzip -q -d ../python ../tar/python.3.12.8.nupkg
fi
# Cygwin의 unzip은 실행 권한 없이 푼다. DLLs의 .pyd까지 권한이 있어야 읽어 들인다.
chmod -R +x ../python/tools
../python/tools/python.exe -c 'import pyexpat'
export PYTHONUTF8=1
# gbuild는 설정할 때의 PATH를 다시 쓴다. svidl이 공식 mergedlo.dll을 찾도록 덧붙인다.
P=$(sed -n 's/^export PATH=//p' config_host.mk | tr -d '\r')
# orcus는 공식 DLL에 링크하므로 컴파일에 필요한 헤더만 푼다.
if [ ! -f "$W/UnpackedTarball/liborcus.done" ]; then
  make.exe -r -j"$JOBS" -f Makefile.gbuild "$W/UnpackedTarball/liborcus.done"
fi
# 이전 설정에 남은 시스템 임시 경로도 작업 폴더로 덮어쓴다.
make.exe -r -j"$JOBS" "TMP=$WORK/tmp" "TMPDIR=$WORK/tmp" "PATH=$P;$(cygpath -m "$OFFICIAL")/program" PYTHON_FOR_BUILD=$WORK/python/tools/python.exe -f Makefile.gbuild $SKIP "$WORK/src/instdir/program/sclo.dll" "$WORK/src/instdir/program/sdlo.dll" "$WORK/src/instdir/program/scfiltlo.dll"
