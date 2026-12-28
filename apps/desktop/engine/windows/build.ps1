<#
Windows용 LibreOffice 엔진을 고쳐 만든다. 공식 배포본은 그대로 두고 Calc 라이브러리(program\sclo.dll),
Impress 라이브러리(program\sdlo.dll), 시트 파일 필터(program\scfiltlo.dll)를 같은 버전의 소스를 고친 포크(rchemist/libreoffice-core)에서 다시
빌드한 것으로 바꾼다. 까닭은 SOURCE.md.

  powershell -ExecutionPolicy Bypass -File apps\desktop\engine\windows\build.ps1 -Official <폴더> -Out <폴더> [-Work C:\dwlo]

-Official  풀어 둔 공식 LibreOffice 26.8.3 x86-64(program\ 을 담은 폴더). 읽기만 한다.
-Out       결과. program\soffice.exe 와 doorwest-patch\(SOURCE.md·빌드 스크립트)가 놓인다.
           scripts\windows_release.ps1 -LibreOffice <Out> 에 그대로 준다.
-Work      소스·Cygwin·빌드 결과를 두는 폴더(약 25 GB, 경로에 빈칸 없이 짧게). 다시 부르면 이어서 한다.

필요한 것: Visual Studio 2022 Build Tools(C++ x64, 14.44)와 Windows SDK. 나머지는 Work에 받고
시스템에는 설치하지 않는다.
#>
param(
    [Parameter(Mandatory)][string]$Official,
    [Parameter(Mandatory)][string]$Out,
    [string]$Work = 'C:\dwlo',
    [int]$Jobs = 3
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

$Repo = 'https://github.com/rchemist/libreoffice-core'
$Commit = 'ef752f62247a15187b2aaed930e4db2ffd4b4972'
$Make = 'https://dev-www.libreoffice.org/bin/cygwin/make-4.2.1-msvc.exe'
$MakeSha256 = '146d6f2b0ea57647b11b506a95048a7be73232e1feeeccbc1013651f992423d8'
$CygwinPackages = 'autoconf,automake,bison,cabextract,flex,gawk,gettext-devel,git,gperf,make,nasm,openssl,patch,perl,' +
    'python3,pkg-config,unzip,wget,zip,xz,perl-Archive-Zip,perl-Font-TTF,perl-IO-String,libxslt,findutils,diffutils,libxml2'

function Get-Checked($url, $file, $sha256) {
    if (-not (Test-Path $file)) {
        & curl.exe -sSfL --retry 5 -o "$file.part" $url
        if ($LASTEXITCODE) { throw "download failed: $url" }
        Move-Item "$file.part" $file
    }
    if ((Get-FileHash $file).Hash -ne $sha256) { throw "SHA-256 mismatch: $file" }
}

$Dlls = 'sclo.dll', 'sdlo.dll', 'scfiltlo.dll'
foreach ($d in $Dlls) { if (-not (Test-Path "$Official\program\$d")) { throw "no program\$d under $Official" } }
if (Test-Path "$Official\doorwest-patch") { throw "$Official is already patched; give the official files" }
foreach ($d in 'dl', 'bin', 'tar', 'tmp', 'ilib') { New-Item -Force -ItemType Directory "$Work\$d" | Out-Null }

# 1. 도구(소스는 build.sh가 포크에서 받는다)
Get-Checked $Make "$Work\bin\make.exe" $MakeSha256
$cygwin = "$Work\cygwin64"
if (-not (Test-Path "$cygwin\bin\git.exe")) {
    $setup = "$Work\dl\setup-x86_64.exe"
    & curl.exe -sSfL -o $setup https://cygwin.com/setup-x86_64.exe
    $want = ((& curl.exe -sSfL https://cygwin.com/sha512.sum) | Select-String 'setup-x86_64.exe').Line.Split(' ')[0]
    if ((Get-FileHash -Algorithm SHA512 $setup).Hash -ne $want) { throw 'SHA-512 mismatch: Cygwin setup' }
    $p = Start-Process -Wait -PassThru $setup -ArgumentList ('--quiet-mode --no-admin --no-shortcuts --no-startmenu ' +
        "--no-desktop --no-replaceonreboot --site https://mirrors.kernel.org/sourceware/cygwin/ --root $cygwin " +
        "--local-package-dir $Work\dl\cygpkg --packages $CygwinPackages")
    if ($p.ExitCode) { throw "Cygwin setup failed: $($p.ExitCode)" }
}

# 2. 공식 DLL의 내보내기 목록으로 가져오기 라이브러리를 만든다(일부 DLL은 이름으로만 가져온다)
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -products * -version '[17,18)' -property installationPath | Select-Object -First 1
$bin = Split-Path (Get-ChildItem "$vs\VC\Tools\MSVC\14.44*\bin\Hostx64\x64\lib.exe" | Select-Object -Last 1).FullName
foreach ($n in 'mergedlo', 'i18nlangtag', 'clewlo', 'orcus-parser', 'orcus') {
    $names = & "$bin\dumpbin.exe" /exports "$Official\program\$n.dll" |
        ForEach-Object { if ($_ -match '^\s+\d+\s+[0-9A-F]+\s+[0-9A-F]{8}\s+(\S+)') { $matches[1] } }
    if (-not $names) { throw "no exports read from $n.dll" }
    [IO.File]::WriteAllLines("$Work\ilib\$n.def", @("LIBRARY $n.dll", 'EXPORTS') + $names)
    & "$bin\lib.exe" /nologo /machine:x64 "/def:$Work\ilib\$n.def" "/out:$Work\ilib\$n.lib" | Out-Null
    if ($LASTEXITCODE) { throw "lib.exe failed: $n" }
}

# 3. 빌드(보통보다 낮은 우선순위)
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
$script = "$Work\tmp\build.sh"
[IO.File]::WriteAllText($script, ([IO.File]::ReadAllText("$here\build.sh") -replace "`r`n", "`n"))
& "$cygwin\bin\bash.exe" --noprofile --norc ($script -replace '\\', '/') ($Work -replace '\\', '/') $Jobs ($Official -replace '\\', '/') $Repo $Commit
if ($LASTEXITCODE) { throw "build failed: $LASTEXITCODE" }

# 4. 공식 파일에 세 DLL만 바꿔 놓는다
if (Test-Path $Out) { throw "$Out exists; remove it first" }
& robocopy.exe $Official $Out /E /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw "robocopy failed: $LASTEXITCODE" }
foreach ($d in $Dlls) { Copy-Item "$Work\src\instdir\program\$d" "$Out\program\$d" -Force }
New-Item -Force -ItemType Directory "$Out\doorwest-patch" | Out-Null
Copy-Item "$here\SOURCE.md", "$here\build.ps1", "$here\build.sh" "$Out\doorwest-patch\"
foreach ($d in $Dlls) { "$d $((Get-FileHash "$Out\program\$d").Hash.ToLower())" }
exit 0
