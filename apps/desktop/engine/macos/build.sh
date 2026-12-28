#!/bin/bash
# macOS용 sd·scfilt 라이브러리(libsdlo.dylib, libscfiltlo.dylib)를 고친 소스로 다시 만든다. 까닭과 쓰는 법은 SOURCE.md.
#
#   build.sh <aarch64|x86_64> <작업 폴더> <공식 LibreOffice.app> [동시 작업 수]
#
# 공식 LibreOffice.app은 읽기만 한다(그 arch의 것). 작업 폴더에 도구·소스·빌드 결과를 두고 시스템에는
# 아무것도 설치하지 않는다. 다시 부르면 이어서 한다. 결과는 <작업 폴더>/out/<arch>/ 아래 두 파일이다.
# x86_64는 Apple silicon에서 --host=x86_64로 빌드하며 빌드 도구는 Rosetta로 돈다.
set -e -o pipefail

usage="build.sh <aarch64|x86_64> <work dir> <official LibreOffice.app> [jobs]"
ARCH=${1:?$usage}
WORK=${2:?$usage}
OFFICIAL=${3:?$usage}
JOBS=${4:-2}

REPO=https://github.com/rchemist/libreoffice-core
COMMIT=ef752f62247a15187b2aaed930e4db2ffd4b4972
# 26.8.3.1의 첫 빌드와, 지금 macOS DMG로 내는 macfix1 빌드(글꼴·아이콘만 다르고 sd와 scfilt 소스는 같다).
BUILD_IDS='861effc5289d539f15c4c18d1ba8579ffd78728b|082986e0cae7a351ff1aec9515dba3c453aec5c0'

case $ARCH in
  aarch64) TRIPLE=aarch64-apple-darwin MACHO=arm64 ;;
  x86_64) TRIPLE=x86_64-apple-darwin MACHO=x86_64 ;;
  *) echo "$usage" >&2; exit 2 ;;
esac
HERE=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$WORK"
WORK=$(cd "$WORK" && pwd)
case $WORK in *' '*) echo "no spaces in the work dir: $WORK" >&2; exit 2 ;; esac
OFFICIAL=$(cd "$OFFICIAL" && pwd)
grep -Eq "buildid=($BUILD_IDS)" "$OFFICIAL/Contents/Resources/versionrc" ||
  { echo "not an official 26.8.3.1 build: $OFFICIAL" >&2; exit 1; }
for lib in libsdlo.dylib libscfiltlo.dylib; do
  [ "$(lipo -archs "$OFFICIAL/Contents/Frameworks/$lib")" = "$MACHO" ] ||
    { echo "not an $ARCH library: $OFFICIAL/Contents/Frameworks/$lib" >&2; exit 1; }
done
[ -x /opt/homebrew/bin/pkg-config ] || { echo "needs /opt/homebrew/bin/pkg-config" >&2; exit 1; }

TOOLS=$WORK/tools
SRC=$WORK/build-$ARCH
mkdir -p "$WORK/dl" "$WORK/tar" "$WORK/tmp/nopc" "$TOOLS/bin"
# 사용자 환경(PATH의 다른 도구, pkg-config가 찾는 라이브러리)이 섞이지 않게 한다.
clean() {
  env -i HOME="$WORK/tmp" TMPDIR="$WORK/tmp" PATH="$TOOLS/bin:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin" \
    GNUMAKE="$TOOLS/bin/make" PKG_CONFIG_LIBDIR="$WORK/tmp/nopc" LANG=en_US.UTF-8 nice -n 15 "$@"
}

# 1. 빌드 도구. macOS에 딸린 것이 낡았거나 없는 것만 받아 SHA-256을 확인하고 작업 폴더에 만든다.
fetch() { # <파일> <주소> <sha256>
  [ -f "$WORK/dl/$1" ] || { curl -sSfL --retry 3 -o "$WORK/dl/$1.part" "$2" && mv "$WORK/dl/$1.part" "$WORK/dl/$1"; }
  echo "$3  $WORK/dl/$1" | shasum -a 256 -c - >/dev/null || { echo "SHA-256 mismatch: $1" >&2; exit 1; }
}
tool() { # <이름> <파일> <주소> <sha256>
  [ -f "$TOOLS/.$1" ] && return
  fetch "$2" "$3" "$4"
  local dir=$WORK/tmp/tool-$1
  mkdir -p "$dir"
  tar -xf "$WORK/dl/$2" -C "$dir" --strip-components=1
  if [ "$1" = ninja ]; then
    (cd "$dir" && clean python3 configure.py --bootstrap && cp ninja "$TOOLS/bin/") >"$WORK/tmp/tool-$1.log" 2>&1
  else
    (cd "$dir" && clean ./configure --prefix="$TOOLS" && clean make -j"$JOBS" && clean make install) >"$WORK/tmp/tool-$1.log" 2>&1
  fi
  touch "$TOOLS/.$1"
}
GNU=https://ftp.gnu.org/gnu
tool m4 m4-1.4.21.tar.xz $GNU/m4/m4-1.4.21.tar.xz f25c6ab51548a73a75558742fb031e0625d6485fe5f9155949d6486a2408ab66
tool make make-4.4.1.tar.gz $GNU/make/make-4.4.1.tar.gz dd16fb1d67bfab79a72f5e8390735c49e3e8e70b4945a15ab1f81ddb78658fb3
tool autoconf autoconf-2.73.tar.gz $GNU/autoconf/autoconf-2.73.tar.gz 259ddfa3bddc799cfb81489cc0f17dfdf1bd6d1505dda53c0f45ff60d6a4f9a7
tool automake automake-1.20.tar.xz $GNU/automake/automake-1.20.tar.xz f6f34dad4cbe395715762b0710f7c511e39bd5cf777e6b95818ccbecf7714248
tool gperf gperf-3.3.tar.gz $GNU/gperf/gperf-3.3.tar.gz fd87e0aba7e43ae054837afd6cd4db03a3f2693deb3619085e6ed9d8d9604ad8
tool ninja ninja-1.13.2.tar.gz https://github.com/ninja-build/ninja/archive/refs/tags/v1.13.2.tar.gz 974d6b2f4eeefa25625d34da3cb36bdcebe7fbce40f4c16ac0835fd1c0cbae17

# 2. 소스. 고친 커밋 하나만 받아, 공식 소스 묶음처럼 .git 없이 둔다(있으면 LibreOffice의 빌드가 훅과
# 하위 저장소를 챙기려 한다).
if [ ! -f "$SRC/doorwest-commit" ]; then
  [ -d "$WORK/git" ] || git init -q --bare "$WORK/git"
  git -C "$WORK/git" fetch -q --depth 1 "$REPO" "$COMMIT"
  mkdir -p "$SRC"
  git -C "$WORK/git" archive "$COMMIT" | tar -x -C "$SRC"
  echo 'lo_sources_ver=26.8.3.1' >"$SRC/sources.ver"
  echo "$COMMIT" >"$SRC/doorwest-commit"
fi
[ "$(cat "$SRC/doorwest-commit")" = "$COMMIT" ] || { echo "$SRC is not $COMMIT; use another work dir" >&2; exit 1; }
cd "$SRC"

# 3. 설정. sd와 scfilt의 컴파일에 쓰이는 값은 공식 빌드와 같게 두고, 두 라이브러리가 쓰지 않는 것만 끈다.
if [ ! -f config_host.mk ]; then
  cat >autogen.input <<OPT
--build=$TRIPLE
--host=$TRIPLE
--with-vendor=DoorWest
--enable-mergelibs=more
--without-java
--without-help
--without-myspell-dicts
--without-galleries
--without-doxygen
--disable-odk
--disable-online-update
--disable-dependency-tracking
--with-external-tar=$WORK/tar
--with-parallelism=$JOBS
PKG_CONFIG=/opt/homebrew/bin/pkg-config
OPT
  clean ./autogen.sh
fi
clean make -r -j"$JOBS" fetch

# 4. sd와 scfilt만 LibreOffice의 정식 빌드 규칙(gbuild)으로 만든다. 다른 라이브러리는 공식 앱의 것으로 링크하고
# (-o: 이미 있는 것으로 친다), 두 라이브러리가 헤더도 쓰지 않는 외부 라이브러리는 건너뛴다. 잘못 건너뛰면
# 컴파일이나 링크가 실패한다.
W=$SRC/workdir
F=$SRC/instdir/LibreOfficeDev.app/Contents/Frameworks
SKIP=()
for f in external/*/ExternalProject_*.mk external/*/ExternalPackage_*.mk; do
  n=${f##*/External}
  n=${n#*_}
  n=${n%.mk}
  case $n in icu | icu_ure | libxslt) continue ;; esac
  SKIP+=(-o "$W/ExternalProject/$n.done" -o "$W/Package/$n.filelist")
done
# 화면 파일의 접근성 검사는 결과물과 상관없다.
for n in $(grep -rhoE 'gb_UIConfig_UIConfig,[A-Za-z0-9_/]+' --include='UIConfig_*.mk' . | sed 's/.*,//' | sort -u); do
  SKIP+=(-o "$W/UIConfig/$n.a11yerrors")
done
mkdir -p "$F" "$W/LinkTarget/Library"
# 공식 라이브러리는 모두 가져다 둔다(이미 만든 것은 덮지 않는다). 빌드 도구가 그것과 그 의존을 읽는다.
cp -Rn "$OFFICIAL/Contents/Frameworks/." "$F/" 2>/dev/null || true
stub() { # <빌드가 찾는 이름> <공식 파일>
  [ -f "$F/$1" ] || cp "$OFFICIAL/Contents/Frameworks/$2" "$F/$1"
  [ -f "$W/LinkTarget/Library/$1.exports" ] || nm -gU "$F/$1" >"$W/LinkTarget/Library/$1.exports"
  SKIP+=(-o "$W/LinkTarget/Library/$1.exports" -o "$F/$1")
}
stub libmergedlo.dylib libmergedlo.dylib
stub libi18nlangtag.dylib libi18nlangtag.dylib
# 빌드 도구 svidl이 링크하는 둘은 공식 배포본에서 libmergedlo.dylib에 합쳐져 있다.
stub libcomphelper.dylib libmergedlo.dylib
stub libtllo.dylib libmergedlo.dylib
stub libsclo.dylib libsclo.dylib
# orcus 헤더만 풀고 링크할 때는 공식 앱의 라이브러리를 쓴다.
orcus=$W/UnpackedTarball/liborcus
clean make -r -j"$JOBS" -f Makefile.gbuild "$orcus.done"
for part in liborcus parser; do
  name=liborcus
  if [ "$part" = parser ]; then name=liborcus-parser; fi
  mkdir -p "$orcus/src/$part/.libs"
  ln -sf "$F/$name-0.21.0.dylib" "$orcus/src/$part/.libs/$name-0.21.dylib"
done
SKIP+=(-o "$W/Package/liborcus.filelist")
clean make -r -j"$JOBS" -f Makefile.gbuild "${SKIP[@]}" "$F/libsdlo.dylib" "$F/libscfiltlo.dylib"

mkdir -p "$WORK/out/$ARCH"
cp "$F/libsdlo.dylib" "$F/libscfiltlo.dylib" "$WORK/out/$ARCH/"
cp "$HERE/SOURCE.md" "$HERE/build.sh" "$WORK/out/$ARCH/"
shasum -a 256 "$WORK/out/$ARCH/libsdlo.dylib" "$WORK/out/$ARCH/libscfiltlo.dylib"
