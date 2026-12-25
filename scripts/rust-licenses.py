#!/usr/bin/env python3
"""도어웨스트 앱에 들어간 Rust 크레이트의 라이선스 고지를 짧게 만든다.

사용법: python3 -I scripts/rust-licenses.py
출력: apps/mobile/src/notices/rust-licenses.md (앱의 오픈소스 고지 화면이 열릴 때만 불러온다),
      apps/desktop/src-tauri/notices/rust-licenses.md (앱 묶음의 licenses 폴더에 담는다)
Rust 의존성이 바뀌면 다시 돌려 함께 커밋한다.

줄이는 규칙
- 앱에 실제로 들어가는 크레이트만: 루트에서 일반(normal) 의존성만 따라가고, proc-macro 크레이트(빌드 때만 실행)는 뺀다.
- 고를 수 있는 라이선스("MIT OR Apache-2.0" 등)는 MIT를 고른다. MIT가 없으면 Apache-2.0, 그다음 첫 항목.
- MIT·Apache-2.0은 원문을 한 번만 싣고, 크레이트별로는 저작권 줄만 남긴다. Apache-2.0 크레이트의 NOTICE 파일은 그대로 싣는다.
- 그 밖의 라이선스는 원문(같은 내용은 한 번)을 싣는다.
"""
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# (Cargo.toml, 출력, 앱 이름, 실리는 대상: 크레이트는 대상들의 합집합)
APPS = [
    ("apps/mobile/src-tauri/Cargo.toml", "apps/mobile/src/notices/rust-licenses.md", "Android·iOS",
     ["aarch64-linux-android", "aarch64-apple-ios"]),
    ("apps/desktop/src-tauri/Cargo.toml", "apps/desktop/src-tauri/notices/rust-licenses.md", "macOS·Windows",
     ["aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc"]),
]
LICENSE_FILE = re.compile(r"^(license|licence|copying|unlicense)", re.I)

MIT_TEXT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def metadata(target, manifest):
    cmd = ["cargo", "metadata", "--format-version", "1", "--filter-platform", target, "--manifest-path", os.path.join(ROOT, manifest)]
    p = subprocess.run(cmd, capture_output=True, text=True, cwd=ROOT)
    if p.returncode != 0:
        p = subprocess.run(cmd + ["--offline"], capture_output=True, text=True, cwd=ROOT)
    if p.returncode != 0:
        sys.stderr.write(p.stderr)
        raise SystemExit("cargo metadata 실패")
    return json.loads(p.stdout)


def shipped_crates(metas):
    out = {}
    for m in metas:
        for p in shipped_one(m):
            out[(p["name"], p["version"])] = p
    return [out[k] for k in sorted(out)]


def shipped_one(meta):
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, stack = {root}, [root]
    while stack:
        for d in nodes[stack.pop()].get("deps", []):
            if not any(k.get("kind") is None for k in d.get("dep_kinds", [])):
                continue
            pkg = pkgs[d["pkg"]]
            # proc-macro는 컴파일러 안에서만 돌고 앱에 실리지 않는다. 그 의존성도 따라가지 않는다.
            if any("proc-macro" in t["kind"] for t in pkg["targets"]):
                continue
            if d["pkg"] not in seen:
                seen.add(d["pkg"])
                stack.append(d["pkg"])
    out = {}
    for pid in seen - {root}:
        p = pkgs[pid]
        out[(p["name"], p["version"])] = p
    return [out[k] for k in sorted(out)]


def choose(expr):
    expr = (expr or "").replace("/", " OR ")
    alts = [a.strip(" ()") for a in re.split(r"\bOR\b", expr) if a.strip(" ()")]
    if "AND" in expr:
        return expr.strip()  # 함께 지켜야 하는 조합은 그대로 둔다.
    for want in ("MIT", "Apache-2.0"):
        for a in alts:
            if a == want or a.startswith(want + " WITH"):
                return want
    return alts[0] if alts else "(표기 없음)"


def read(path):
    with open(path, "rb") as f:
        return f.read().decode("utf-8", "replace").replace("\r\n", "\n").strip()


def files(pkg, pattern=LICENSE_FILE):
    d = os.path.dirname(pkg["manifest_path"])
    names = sorted(n for n in os.listdir(d) if pattern.match(n) and os.path.isfile(os.path.join(d, n)))
    if pkg.get("license_file"):
        names.append(pkg["license_file"])
    return [os.path.join(d, n) for n in dict.fromkeys(names)]


def copyright_lines(pkg, chosen):
    lines = []
    for path in files(pkg):
        base = os.path.basename(path).upper()
        if chosen == "MIT" and "APACHE" in base:
            continue
        if chosen == "Apache-2.0" and "MIT" in base:
            continue
        for ln in read(path).splitlines():
            s = ln.strip()
            if re.match(r"^(copyright|\(c\)|©)", s, re.I) and "notice" not in s.lower() and "[yyyy]" not in s and "owner]" not in s:
                lines.append(s)
    if not lines:
        authors = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in pkg.get("authors") or [])
        lines.append(f"Copyright (c) {authors or 'the ' + pkg['name'] + ' developers'}")
    return list(dict.fromkeys(lines))


def apache_text(crates):
    for pkg in crates:
        for path in files(pkg):
            t = read(path)
            if "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION" in t:
                return t.split("END OF TERMS AND CONDITIONS")[0].strip() + "\n\nEND OF TERMS AND CONDITIONS"
    raise SystemExit("Apache-2.0 원문을 찾지 못했다")


def write(manifest, out, label, targets):
    crates = shipped_crates([metadata(t, manifest) for t in targets])
    rows, notices, others = [], [], {}
    for pkg in crates:
        chosen = choose(pkg.get("license"))
        cr = copyright_lines(pkg, chosen) if chosen in ("MIT", "Apache-2.0") else []
        rows.append((pkg["name"], pkg["version"], chosen, cr))
        if chosen == "Apache-2.0":
            for path in files(pkg, re.compile(r"^notice", re.I)):
                notices.append((pkg["name"], read(path)))
        elif chosen != "MIT":
            texts = [read(p) for p in files(pkg)] or [f"(크레이트에 라이선스 파일이 없음. 표기: {pkg.get('license')})"]
            for t in texts:
                others.setdefault(re.sub(r"\s+", " ", t), [t, chosen, []])[2].append(f"{pkg['name']} {pkg['version']}")

    md = [f"# Rust 구성요소 라이선스\n\n도어웨스트 앱({label})에 들어간 Rust 크레이트 {len(rows)}개입니다. 여러 라이선스 중 고를 수 있는 크레이트는 MIT를 따릅니다. `scripts/rust-licenses.py`로 생성.\n"]
    md.append("## 크레이트\n")
    for name, ver, lic, cr in rows:
        md.append(f"- **{name}** {ver} — {lic}" + ("".join(f"\n  {c}" for c in cr)))
    md.append("\n## MIT License\n\n위 목록에서 MIT인 크레이트의 저작권 표시와 함께 다음 조건이 적용됩니다.\n\n```text\n" + MIT_TEXT + "\n```")
    if any(r[2] == "Apache-2.0" for r in rows):
        md.append("\n## Apache License 2.0\n\n```text\n" + apache_text(crates) + "\n```")
    for name, t in notices:
        md.append(f"\n## NOTICE — {name}\n\n```text\n{t}\n```")
    for t, lic, who in others.values():
        md.append(f"\n## {lic} — {', '.join(who)}\n\n```text\n{t}\n```")
    text = "\n".join(md) + "\n"
    out = os.path.join(ROOT, out)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out, "w", encoding="utf-8") as f:
        f.write(text)
    print(f"{label} crates={len(rows)} other_texts={len(others)} notices={len(notices)} bytes={len(text.encode())}")


if __name__ == "__main__":
    for app in APPS:
        write(*app)
