<#
Windows 설치 파일(NSIS, 사용자별 설치)을 만들고 크기와 SHA-256을 찍는다. 서명하지 않고 어디에도 올리지 않는다.

  powershell -ExecutionPolicy Bypass -File scripts\windows_release.ps1 [-LibreOffice <폴더>] [-DebugBuild] [-NoEngine]

-LibreOffice  이미 풀어 둔 LibreOffice(program\ 을 담은 폴더). 없으면 공식 MSI를 내려받아
              SHA-256을 확인하고 msiexec /a로 푼다(시스템에 설치하지 않는다).
              고쳐 빌드한 엔진은 그 폴더에 doorwest-patch\ 를 둔다: SOURCE.md(바탕이 된 원본 태그·
              고친 소스의 주소와 커밋·빌드 방법)와 *.patch. 둘 다 licenses에 함께 담는다.
-NoEngine     LibreOffice 없이(설치·연결 확인용).

설치 폴더의 배치: <설치>\LibreOffice\program, <설치>\licenses\LibreOffice\
#>
param(
    [string]$LibreOffice,
    [switch]$DebugBuild,
    [switch]$NoEngine
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Version = '26.8.3'
$Msi = "LibreOffice_${Version}_Win_x86-64.msi"
$MsiSha = '0e6918c273eabbdbbd800ee0dacbbf130a14c13c2e4cec861b06dd59e015bf94'
$Url = "https://download.documentfoundation.org/libreoffice/stable/$Version/win/x86_64/$Msi"

$app = Split-Path -Parent $PSScriptRoot
$out = [IO.Path]::GetFullPath((Join-Path $app '..\..\build\windows'))
$cache = if ($env:DOORWEST_LO_CACHE) { $env:DOORWEST_LO_CACHE } else { Join-Path $env:LOCALAPPDATA 'doorwest-lo' }
New-Item -ItemType Directory -Force $out, $cache | Out-Null

function Copy-Tree($from, $to, [string[]]$extra) {
    robocopy $from $to /E /NFL /NDL /NJH /NJS /NP @extra | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy $from -> $to failed ($LASTEXITCODE)" }
}

$resources = @{}
$unpackedHere = -not $LibreOffice
if (-not $NoEngine) {
    if (-not $LibreOffice) {
        $file = Join-Path $cache $Msi
        if (-not (Test-Path $file) -or (Get-FileHash $file).Hash -ne $MsiSha) {
            Write-Output "download $Url"
            Invoke-WebRequest $Url -OutFile $file -UseBasicParsing
        }
        $got = (Get-FileHash $file).Hash.ToLower()
        if ($got -ne $MsiSha) { Remove-Item $file; throw "SHA-256 mismatch for ${Msi}: $got" }
        $LibreOffice = Join-Path $cache $Version
        if (-not (Test-Path "$LibreOffice\program\soffice.exe")) {
            $p = Start-Process msiexec.exe -Wait -PassThru -ArgumentList "/a `"$file`" /qn TARGETDIR=`"$LibreOffice`""
            if ($p.ExitCode -ne 0) { throw "msiexec /a failed ($($p.ExitCode))" }
        }
    }
    if (-not (Test-Path "$LibreOffice\program\soffice.exe")) { throw "no program\soffice.exe under $LibreOffice" }

    $stage = Join-Path $cache 'stage'
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    $lo = Join-Path $stage 'LibreOffice'
    # 도움말은 앱이 쓰지 않는다. System·System64·Fonts는 MSI 설치 때 Windows 폴더로 가는 것들이다.
    Copy-Tree $LibreOffice $lo @('/XD', "$LibreOffice\doorwest-patch", "$LibreOffice\help", "$LibreOffice\System", "$LibreOffice\System64", "$LibreOffice\Fonts", '/XF', '*.msi')
    # Visual C++ 런타임은 시스템에 설치하지 않으므로 program 곁에 둔다.
    if (Test-Path "$LibreOffice\System64") { Copy-Item "$LibreOffice\System64\*.dll" "$lo\program" -Force }
    if (Test-Path "$LibreOffice\Fonts") { Copy-Tree "$LibreOffice\Fonts" "$lo\share\fonts\truetype" @() }
    # 앱이 쓰지 않는 다른 언어의 맞춤법 사전과 화면 번역을 뺀다(한국어·영어만 남긴다). 사본에서만 지운다.
    $ext = Join-Path $lo 'share\extensions'
    $res = Join-Path $lo 'program\resource'
    foreach ($need in "$ext\dict-ko", "$ext\dict-en", "$res\ko", "$res\common") {
        if (-not (Test-Path $need -PathType Container)) { throw "LibreOffice layout changed: $need is missing, not trimming" }
    }
    Get-ChildItem $ext -Directory -Filter 'dict-*' | Where-Object { $_.Name -notin 'dict-ko', 'dict-en' } | Remove-Item -Recurse -Force
    # common은 언어와 무관한 자원이다. en-US는 program에 들어 있어 폴더가 없다.
    Get-ChildItem $res -Directory | Where-Object { $_.Name -notmatch '^(ko|en(_[A-Z]+)?|common)$' } | Remove-Item -Recurse -Force

    $licenses = Join-Path $stage 'licenses'
    New-Item -ItemType Directory -Force $licenses | Out-Null
    Get-ChildItem $lo -File | Where-Object { $_.Name -match '(?i)^(license|licence|notice|credits)' } | Copy-Item -Destination $licenses
    $head = @"
LibreOffice $Version (Windows x86-64)
Mozilla Public License 2.0 — https://www.mozilla.org/MPL/2.0/
원본 소스: https://download.documentfoundation.org/libreoffice/src/$Version/
"@
    $patch = "$LibreOffice\doorwest-patch"
    if (Test-Path $patch) {
        $patches = @(Get-ChildItem $patch -Filter *.patch)
        if (-not (Test-Path "$patch\SOURCE.md") -or -not $patches) { throw "$patch needs SOURCE.md and *.patch" }
        New-Item -ItemType Directory -Force (Join-Path $licenses 'patches') | Out-Null
        $patches | Copy-Item -Destination (Join-Path $licenses 'patches')
        $body = @"
이 LibreOffice는 도어웨스트가 고쳐 빌드한 것이다. The Document Foundation이 낸 바이너리가 아니다.
적용한 패치: patches\ ($(($patches.Name) -join ', '))
담을 때 도움말과 한국어·영어가 아닌 사전·화면 번역은 뺐다.
$(Get-Content -Raw -Encoding utf8 "$patch\SOURCE.md")
"@
    } elseif ($unpackedHere) {
        $body = @"
The Document Foundation의 배포본: $Url
SHA-256: $MsiSha
바이너리는 바꾸지 않았다(도움말과 한국어·영어가 아닌 사전·화면 번역을 뺐고, 런타임 DLL과 글꼴의 자리를 옮겼다).
"@
    } else {
        # 빌드 때 지정한 폴더는 이 스크립트가 원본인지 확인하지 못한다.
        $body = "빌드할 때 지정한 LibreOffice 폴더를 담았다(도움말과 한국어·영어가 아닌 사전·화면 번역은 뺐다). 바탕이 된 배포본: $Url"
    }
    "$head$([Environment]::NewLine)$body" | Set-Content -Encoding utf8 (Join-Path $licenses 'SOURCE.txt')

    $resources[($lo -replace '\\', '/') + '/'] = 'LibreOffice/'
    $resources[($licenses -replace '\\', '/') + '/'] = 'licenses/LibreOffice/'
}

$config = Join-Path $out 'release.conf.json'
# PowerShell 5.1의 -Encoding utf8은 BOM을 붙인다.
[IO.File]::WriteAllText($config, (@{ bundle = @{ resources = $resources } } | ConvertTo-Json -Depth 5))

Push-Location $app
try {
    $tauri = @('tauri', 'build', '--bundles', 'nsis', '--config', $config)
    if ($DebugBuild) { $tauri += '--debug' }
    & pnpm @tauri
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed ($LASTEXITCODE)" }
} finally { Pop-Location }

$profileDir = if ($DebugBuild) { 'debug' } else { 'release' }
$appVersion = (Get-Content -Raw -Encoding utf8 "$app\src-tauri\tauri.conf.json" | ConvertFrom-Json).version
$built = Get-ChildItem "$app\src-tauri\target\$profileDir\bundle\nsis\*_${appVersion}_*-setup.exe" |
    Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $built) { throw 'installer not found' }
# 내려받는 이름은 ASCII로 한다.
$setup = Join-Path $out "DoorWest_${appVersion}_x64-setup.exe"
Copy-Item $built.FullName $setup -Force
Write-Output "installer: $setup"
Write-Output ("size: {0} bytes ({1:N1} MiB)" -f (Get-Item $setup).Length, ((Get-Item $setup).Length / 1MB))
Write-Output "sha256: $((Get-FileHash $setup).Hash.ToLower())"
Write-Output "signature: $((Get-AuthenticodeSignature $setup).Status)"
