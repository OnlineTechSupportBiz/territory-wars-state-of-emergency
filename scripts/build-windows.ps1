# Copyright 2026 Online Tech Support LLC
# Territory Wars - State of Emergency: Windows 11 build helper.
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1            # build release
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1 -Test      # test + build
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1 -Package   # build + zip
#   powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1 -RunDemo   # build + launch demo
param(
    [switch]$Test,
    [switch]$Package,
    [switch]$RunDemo,
    [switch]$Run
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'Rust is not installed. Install it from https://rustup.rs (default MSVC toolchain) and reopen PowerShell.'
}

if ($Test) {
    Write-Host '== cargo test ==' -ForegroundColor Cyan
    cargo test
    if ($LASTEXITCODE -ne 0) { throw 'cargo test failed' }
}

Write-Host '== cargo build --release ==' -ForegroundColor Cyan
cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$exe = Join-Path $root 'target\release\territory-wars.exe'
if (-not (Test-Path $exe)) { throw "Build finished but $exe was not found." }

$dist = Join-Path $root 'dist\territory-wars-windows-x64'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
Copy-Item $exe (Join-Path $dist 'territory-wars.exe') -Force
# Optional external overrides: the defaults are already embedded in the exe.
Copy-Item (Join-Path $root 'assets\config.json') (Join-Path $dist 'config.json') -Force
Copy-Item (Join-Path $root 'README-WINDOWS.txt') (Join-Path $dist 'README-WINDOWS.txt') -Force
Copy-Item (Join-Path $root 'scripts\go-live.bat') (Join-Path $dist 'go-live.bat') -Force
# Batch launchers for double-click use.
Set-Content -Path (Join-Path $dist 'demo.bat') -Encoding ASCII -Value '@echo off', 'start "" "%~dp0territory-wars.exe" --demo'
Set-Content -Path (Join-Path $dist 'live-bots.bat') -Encoding ASCII -Value '@echo off', 'start "" "%~dp0territory-wars.exe" --bots', 'timeout /t 2 /nobreak >nul', 'call "%~dp0go-live.bat"'
Set-Content -Path (Join-Path $dist 'territory-wars.bat') -Encoding ASCII -Value '@echo off', 'start "" "%~dp0territory-wars.exe" %*'
# TikTok bridge (small, no node_modules needed).
$bridgeDest = Join-Path $dist 'bridge'
if (Test-Path $bridgeDest) { Remove-Item $bridgeDest -Recurse -Force }
New-Item -ItemType Directory -Force -Path $bridgeDest | Out-Null
Copy-Item (Join-Path $root 'bridge\package.json') $bridgeDest -Force
Copy-Item (Join-Path $root 'bridge\tiktok-bridge.mjs') $bridgeDest -Force
Copy-Item (Join-Path $root 'bridge\host.env.example') $bridgeDest -Force

if ($Package) {
    $zip = Join-Path $root 'dist\territory-wars-windows-x64.zip'
    if (Test-Path $zip) { Remove-Item $zip -Force }
    Compress-Archive -Path (Join-Path $dist '*') -DestinationPath $zip -Force
    Write-Host "Package: $zip" -ForegroundColor Green
}

Write-Host "Built: $exe" -ForegroundColor Green
Write-Host "Copied: $dist" -ForegroundColor Green

if ($RunDemo -or $Run) {
    $a = @()
    if ($RunDemo) { $a += '--demo' }
    & (Join-Path $dist 'territory-wars.exe') @a
}
