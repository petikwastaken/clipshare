# Release build of the Windows client with ffmpeg bundled.
# Output: client\dist\Clipshare\ (clipshare.exe, clipshare-ui.exe, ffmpeg.exe), a zip and
# Clipshare-<version>-setup.exe (installer/clipshare.iss, needs Inno Setup 6) next to it.
#
#   .\dist.ps1                          # ffmpeg from client\vendor\ffmpeg.exe, else from PATH
#   .\dist.ps1 -Ffmpeg C:\ffmpeg\bin\ffmpeg.exe
#
# client\vendor\ffmpeg.exe comes from client\ffmpeg\build.sh (MSYS2): a minimal LGPL build
# with only what the client uses (~24 MB). Its ffmpeg-LICENSE.txt and ffmpeg-BUILD.txt go
# into the package too. Any other ffmpeg needs libsvtav1; ship its license yourself.
param([string]$Ffmpeg = "")
$ErrorActionPreference = "Stop"
$root = $PSScriptRoot

if (-not $Ffmpeg) {
    $vendor = Join-Path $root "vendor\ffmpeg.exe"
    if (Test-Path $vendor) { $Ffmpeg = $vendor }
    elseif (Get-Command ffmpeg -ErrorAction SilentlyContinue) { $Ffmpeg = (Get-Command ffmpeg).Source }
    else { throw "ffmpeg.exe not found: put it in client\vendor\ or pass -Ffmpeg <path>" }
}
$encoders = & $Ffmpeg -hide_banner -encoders 2>$null | Out-String
if ($encoders -notmatch "libsvtav1") { throw "$Ffmpeg has no libsvtav1 encoder" }

# cargo writes progress to stderr; in Windows PowerShell that must not stop the script.
$ErrorActionPreference = "Continue"
# MSVC environment (outside "Developer PowerShell for VS").
if (-not (Get-Command link.exe -ErrorAction SilentlyContinue) -or -not $env:VCINSTALLDIR) {
    $vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
    cmd /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul 2>&1 && cd /d `"$root`" && cargo build --release"
} else {
    Push-Location $root; cargo build --release; Pop-Location
}
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$ErrorActionPreference = "Stop"

$release = Join-Path $root "target\release"
# Also next to the dev build, so target\release\clipshare.exe converts without PATH.
Copy-Item $Ffmpeg (Join-Path $release "ffmpeg.exe") -Force

$version = (Select-String -Path (Join-Path $root "daemon\Cargo.toml") -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
# A new version is set in four places; a forgotten one would show two versions in one release.
$v4 = ($version -split '\.') + '0' | Select-Object -First 4
$checks = @{
    "ui\Cargo.toml"       = '^version = "' + [regex]::Escape($version) + '"'
    "ui\tauri.conf.json"  = '"version": "' + [regex]::Escape($version) + '"'
    "daemon\clipshare.rc" = 'FILEVERSION ' + ($v4 -join ',')
}
foreach ($f in $checks.Keys) {
    if (-not (Select-String -Path (Join-Path $root $f) -Pattern $checks[$f] -Quiet)) {
        throw "Version $version from daemon\Cargo.toml is not set in $f"
    }
}
$out = Join-Path $root "dist\Clipshare"
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item (Join-Path $release "clipshare.exe"), (Join-Path $release "clipshare-ui.exe"), (Join-Path $release "ffmpeg.exe") $out
foreach ($f in "ffmpeg-LICENSE.txt", "ffmpeg-BUILD.txt") {
    $p = Join-Path (Split-Path $Ffmpeg) $f
    if (Test-Path $p) { Copy-Item $p $out }
}
$zip = Join-Path $root "dist\Clipshare-$version-windows.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $out -DestinationPath $zip
# Installer (Inno Setup 6, free: winget install JRSoftware.InnoSetup). Skipped when missing.
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iscc) {
    & $iscc /Q "/DAppVersion=$version" "/DSrc=$out" "/DOut=$(Join-Path $root 'dist')" (Join-Path $root "installer\clipshare.iss")
    if ($LASTEXITCODE -ne 0) { throw "installer build failed" }
    $setup = Join-Path $root "dist\Clipshare-$version-setup.exe"
    Write-Host "Installer: $setup ($([math]::Round((Get-Item $setup).Length / 1MB)) MB)"
} else {
    Write-Host "Inno Setup not found, no installer (winget install JRSoftware.InnoSetup)"
}
Write-Host "Done: $out"
Write-Host "      $zip ($([math]::Round((Get-Item $zip).Length / 1MB)) MB)"
