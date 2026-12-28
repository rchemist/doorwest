#!/usr/bin/env python3
"""LibreOffice를 도어웨스트 .app에 담는다(macOS 배포 빌드, fastlane mac build가 부른다).

  mac_libreoffice.py fetch <arch>                  공식 DMG를 내려받아 SHA-256을 확인한다(캐시).
  mac_libreoffice.py inject <arch> <DoorWest.app>  LibreOffice.app·라이선스를 넣고, 고친 libsdlo.dylib과 libscfiltlo.dylib으로 바꾼 뒤
                                                   안쪽 코드를 모두 다시 서명한다.

arch는 aarch64 또는 x86_64. LibreOffice는 CPU 종류별 배포라 universal은 만들지 않는다.
받은 DMG는 저장소 밖(~/.cache/doorwest-lo, DOORWEST_LO_CACHE로 바꿈)에 두고 바이너리는 커밋하지 않는다.
Frameworks/libsdlo.dylib과 libscfiltlo.dylib을 고쳐 빌드한 것으로 바꾸고(MPL-2.0, engine/macos/SOURCE.md) 나머지는 공식
바이너리를 그대로 담는다. 서명만 우리 Developer ID로 바꾼다. 고친 파일은 engine/macos/build.sh로 만들어
<캐시>/patch/<arch>/에 두거나 DOORWEST_LO_PATCH=<patch 폴더>로 준다. SHA-256이 아래 표와 다르면
멈춘다.
"""
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

VERSION = "26.8.3"
# The Document Foundation이 내는 값(<DMG 주소>.sha256). 받은 파일과 이 표를 모두 확인한다.
RELEASES = {
    "aarch64": (
        "aarch64",
        "LibreOffice_26.8.3_MacOS_aarch64.dmg",
        "66524a2350123ab7dfd48c76be86f3e8e371fb2e2acb606cd0e734e9aa455454",
    ),
    "x86_64": (
        "x86_64",
        "LibreOffice_26.8.3_MacOS_x86-64.dmg",
        "b9d0061af6f447c2aa3a866a11a77d66e56fe1b7cbd7020442ade7a92a3a6f6b",
    ),
}
# 고친 라이브러리(engine/macos/build.sh의 결과). 다시 빌드하면 이 값을 함께 바꾼다.
PATCHED_SD = {
    "aarch64": "59477240823aec704c221c81654c11832c826d4496079ace3b97c1f48253ea67",
    "x86_64": "3810af3f2463b3a6aa84408806c9631d6b90246cd34ae4f0aa1c86cfacdc0b8f",
}
PATCHED_SCFILT = {
    "aarch64": "4aabcbb37db7961154ad22e9a23d6d48f6c853d9334f3ff2ef125b1be920155a",
    "x86_64": "37d6fc2a20e1989fc761f2bff740ef1d5e176cbc9f47f933c7e35492b8ceab77",
}
SD = "Contents/Frameworks/libsdlo.dylib"
SCFILT = "Contents/Frameworks/libscfiltlo.dylib"
ENGINE = Path(__file__).resolve().parent.parent / "engine" / "macos"
BASE = "https://download.documentfoundation.org/libreoffice/stable"
IDENTITY = os.environ.get(
    "DOORWEST_MAC_IDENTITY", "Developer ID Application: Rchemist Co.,ltd. (G9VR8GCFRQ)"
)
# 도움말 문서는 앱 화면이 쓰지 않는다(엔진만 쓴다).
PRUNE = ["Contents/Resources/help"]
MACHO_MAGIC = {
    b"\xcf\xfa\xed\xfe",  # 64-bit
    b"\xce\xfa\xed\xfe",  # 32-bit
    b"\xca\xfe\xba\xbe",  # fat
    b"\xbe\xba\xfe\xca",
}


def cache_dir() -> Path:
    return Path(os.environ.get("DOORWEST_LO_CACHE", "~/.cache/doorwest-lo")).expanduser()


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def fetch(arch: str) -> Path:
    folder, name, want = RELEASES[arch]
    cache = cache_dir()
    cache.mkdir(parents=True, exist_ok=True)
    dmg = cache / name
    url = f"{BASE}/{VERSION}/mac/{folder}/{name}"
    if not dmg.exists() or sha256(dmg) != want:
        part = dmg.with_suffix(".part")
        print(f"download {url}", flush=True)
        with urllib.request.urlopen(url) as r, part.open("wb") as out:
            shutil.copyfileobj(r, out)
        part.replace(dmg)
    got = sha256(dmg)
    if got != want:
        dmg.unlink()
        sys.exit(f"SHA-256 mismatch for {name}: {got} != {want}")
    # 배포처가 같은 값을 게시하고 있는지도 확인한다(표가 낡았을 때 알아차리려고).
    try:
        with urllib.request.urlopen(url + ".sha256", timeout=30) as r:
            published = r.read().decode().split()[0]
        if published != want:
            sys.exit(f"published SHA-256 differs from the pinned one for {name}: {published}")
    except OSError as e:
        print(f"note: published checksum not reachable ({e}); pinned value matched", flush=True)
    print(f"ok {dmg} sha256={got}", flush=True)
    return dmg


def patched_library(arch: str, library: str, hashes: dict[str, str]) -> Path:
    if arch not in hashes:
        sys.exit(f"missing SHA-256 for {arch} {library}")
    folder = os.environ.get("DOORWEST_LO_PATCH")
    path = (Path(folder).expanduser() if folder else cache_dir() / "patch") / arch / Path(library).name
    if not path.is_file():
        sys.exit(f"missing patched library: {path} (build it with {ENGINE / 'build.sh'})")
    got = sha256(path)
    if got != hashes[arch]:
        sys.exit(f"SHA-256 mismatch for {path}: {got} != {hashes[arch]}")
    return path


def run(*cmd: str, **kw) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, check=True, **kw)


def is_macho(path: Path) -> bool:
    try:
        with path.open("rb") as f:
            return f.read(4) in MACHO_MAGIC
    except OSError:
        return False


def sign(path: Path, entitlements: Path | None = None) -> None:
    cmd = [
        "codesign", "--force", "--timestamp", "--options", "runtime",
        "--sign", IDENTITY,
    ]
    if entitlements:
        cmd += ["--entitlements", str(entitlements)]
    run(*cmd, str(path), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def sign_tree(lo: Path, entitlements: Path | None) -> None:
    """안쪽부터: Mach-O 파일 → 안쪽 번들(.app·.framework) → LibreOffice.app."""
    files, bundles = [], []
    for dirpath, dirnames, filenames in os.walk(lo):
        d = Path(dirpath)
        for n in list(dirnames):
            p = d / n
            if p.is_symlink():
                dirnames.remove(n)  # 따라가지 않는다(Versions/Current 등)
            elif n.endswith((".app", ".framework", ".xpc")):
                bundles.append(p)
        for n in filenames:
            p = d / n
            if not p.is_symlink() and is_macho(p):
                files.append(p)
    print(f"sign {len(files)} binaries, {len(bundles)} nested bundles", flush=True)
    for p in files:
        sign(p, entitlements if p.parent.name == "MacOS" else None)
    # 깊은 번들부터
    for p in sorted(bundles, key=lambda q: len(q.parts), reverse=True):
        sign(p, None)
    sign(lo, entitlements)


def inject(arch: str, app: Path) -> None:
    dmg = fetch(arch)
    # 둘 다 확인한 뒤에 앱을 건드린다.
    patches = {
        SD: patched_library(arch, SD, PATCHED_SD),
        SCFILT: patched_library(arch, SCFILT, PATCHED_SCFILT),
    }
    resources = app / "Contents" / "Resources"
    target = resources / "LibreOffice.app"
    if target.exists():
        shutil.rmtree(target)
    mount = Path(tempfile.mkdtemp(prefix="dw-lo-mnt-"))
    try:
        run("hdiutil", "attach", "-nobrowse", "-readonly", "-noverify", "-mountpoint", str(mount), str(dmg),
            stdout=subprocess.DEVNULL)
        try:
            run("ditto", str(mount / "LibreOffice.app"), str(target))
            licenses = resources / "licenses" / "LibreOffice"
            licenses.mkdir(parents=True, exist_ok=True)
            for src in (mount / "LICENSEs").glob("*"):
                shutil.copy2(src, licenses / src.name)
            for src in (mount / "READMEs").glob("*"):
                shutil.copy2(src, licenses / src.name)
        finally:
            run("hdiutil", "detach", "-force", str(mount), stdout=subprocess.DEVNULL)
    finally:
        shutil.rmtree(mount, ignore_errors=True)
    # x86_64 링커는 서명을 붙이지 않는다. 안쪽이 모두 서명돼 있어야 sign_tree가 soffice를 서명할 수 있다.
    for rel, src in patches.items():
        shutil.copy(src, target / rel)
        sign(target / rel)
    shutil.copy2(ENGINE / "SOURCE.md", resources / "licenses" / "LibreOffice" / "SOURCE-doorwest.md")
    for rel in PRUNE:
        shutil.rmtree(target / rel, ignore_errors=True)
    (resources / "licenses" / "LibreOffice" / "SOURCE.txt").write_text(
        f"LibreOffice {VERSION} (The Document Foundation), Mozilla Public License 2.0.\n"
        f"macOS {arch} release binaries from {BASE}/{VERSION}/mac/\n"
        f"({RELEASES[arch][1]}, SHA-256 {RELEASES[arch][2]}).\n"
        f"Two files, {SD} and {SCFILT}, were rebuilt by DoorWest from modified source (see SOURCE-doorwest.md);\n"
        "every other file is unmodified. All code signatures were replaced.\n"
        "Source: https://github.com/LibreOffice/core/tree/libreoffice-26.8.3.1-macfix1\n"
        "Modified source: https://github.com/rchemist/libreoffice-core (branch doorwest-26.8.3, commit ef752f62247a15187b2aaed930e4db2ffd4b4972)\n"
        "Third-party licenses: LICENSE.html next to this file and LibreOffice.app/Contents/Resources/CREDITS.fodt.\n",
        encoding="utf-8",
    )
    ent = os.environ.get("DOORWEST_LO_ENTITLEMENTS")
    sign_tree(target, Path(ent) if ent else None)
    size = sum(f.stat().st_size for f in target.rglob("*") if f.is_file() and not f.is_symlink())
    print(f"bundled LibreOffice {VERSION} {arch}: {size / 1e6:.0f} MB", flush=True)


def main(argv: list[str]) -> None:
    if len(argv) >= 3 and argv[1] == "fetch" and argv[2] in RELEASES:
        fetch(argv[2])
    elif len(argv) == 4 and argv[1] == "inject" and argv[2] in RELEASES:
        inject(argv[2], Path(argv[3]))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv)
