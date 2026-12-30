# Installer of the client with the built-in recorder: client\dist\Clipshare-<version>-setup.exe
# (installer\clipshare.iss, needs Inno Setup 6: winget install JRSoftware.InnoSetup).
#
#   .\dist.ps1
#
# client\vendor\ffmpeg.exe comes from client\ffmpeg\build.sh (MSYS2): a minimal LGPL build with only what the client
# uses. Its ffmpeg-LICENSE.txt and ffmpeg-BUILD.txt go into the package too.
# CARGO_TARGET_DIR is respected. A new version is set in daemon\Cargo.toml and the three files checked below.
param([string]$Ffmpeg = "")
$ErrorActionPreference = "Stop"
$next = $PSScriptRoot
$root = Split-Path $next
if (-not $Ffmpeg) { $Ffmpeg = Join-Path $root "vendor\ffmpeg.exe" }
if (-not (Test-Path $Ffmpeg)) { throw "ffmpeg.exe not found: build it with client\ffmpeg\build.sh or pass -Ffmpeg <path>" }

# An older build of ffmpeg starts and then fails on the first clip, so ask it for everything the client uses.
$can = (& $Ffmpeg -hide_banner -encoders) + (& $Ffmpeg -hide_banner -filters) + (& $Ffmpeg -hide_banner -decoders) | Out-String
foreach ($x in "libsvtav1", "av1_nvenc", "h264_mf", "h264_nvenc", " aac ", "mjpeg", "aresample", "amix", "alimiter", "scale", "libdav1d") {
    if ($can -notmatch [regex]::Escape($x)) { throw "$Ffmpeg does not have '$($x.Trim())': run client\ffmpeg\build.sh again" }
}

$version = (Select-String -Path "$next\daemon\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$v4 = ($version -split '\.') + '0' | Select-Object -First 4
$checks = @{
    "$next\ui\Cargo.toml"       = '^version = "' + [regex]::Escape($version) + '"'
    "$next\ui\tauri.conf.json"  = '"version": "' + [regex]::Escape($version) + '"'
    "$next\daemon\clipshare.rc" = 'FILEVERSION ' + ($v4 -join ',')
}
foreach ($f in $checks.Keys) {
    if (-not (Select-String -Path $f -Pattern $checks[$f] -Quiet)) { throw "Version $version from daemon\Cargo.toml is not set in $f" }
}

# cargo writes progress to stderr; in Windows PowerShell that must not stop the script.
$ErrorActionPreference = "Continue"
$build = "cargo build --release -p clipshare-next-daemon -p clipshare-next-ui -p clipshare-capture"
if (-not (Get-Command link.exe -ErrorAction SilentlyContinue) -or -not $env:VCINSTALLDIR) {
    $vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
    cmd /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul 2>&1 && cd /d `"$root`" && $build"
} else {
    Push-Location $root; cmd /c $build; Pop-Location
}
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$ErrorActionPreference = "Stop"

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$dist = Join-Path $root "dist"
$out = Join-Path $dist "Clipshare Next"
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force $out | Out-Null
foreach ($x in "clipshare-next.exe", "clipshare-next-ui.exe", "clipshare-capture.exe") { Copy-Item (Join-Path $target "release\$x") $out }
Copy-Item $Ffmpeg (Join-Path $out "ffmpeg.exe")
# A fresh Windows has no Visual C++ runtime, a program that asks for it does not start there.
foreach ($x in Get-ChildItem $out -Filter *.exe) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($x.FullName))
    if ($text -match "(?i)(VCRUNTIME140|MSVCP140|libgcc_s|libwinpthread)[\w-]*\.dll") { throw "$($x.Name) needs $($matches[0])" }
}
foreach ($f in "ffmpeg-LICENSE.txt", "ffmpeg-BUILD.txt") {
    $p = Join-Path (Split-Path $Ffmpeg) $f
    if (Test-Path $p) { Copy-Item $p $out } else { throw "$p is missing: the LGPL wants it next to ffmpeg.exe" }
}
Copy-Item (Join-Path (Split-Path $root) "LICENSE") (Join-Path $out "LICENSE.txt")

$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 not found (winget install JRSoftware.InnoSetup)" }
& $iscc /Q "/DAppVersion=$version" "/DSrc=$out" "/DOut=$dist" "$next\installer\clipshare.iss"
if ($LASTEXITCODE -ne 0) { throw "installer build failed" }
$setup = Join-Path $dist "Clipshare-$version-setup.exe"
Write-Host "Done: $setup ($([math]::Round((Get-Item $setup).Length / 1MB)) MB)"
