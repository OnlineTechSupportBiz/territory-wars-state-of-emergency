@echo off
REM Copyright 2026 Online Tech Support LLC
setlocal
cd /d "%~dp0bridge"
where node >nul 2>nul
if errorlevel 1 (
  echo Node.js is not installed. Install the LTS version from https://nodejs.org and run this again.
  pause
  exit /b 1
)
set /p HANDLE=Enter your TikTok username (without @): 
if "%HANDLE%"=="" exit /b 1
if not exist node_modules (
  echo First time setup: installing the TikTok connector...
  call npm install
  if errorlevel 1 (
    echo npm install failed. Check your internet connection and try again.
    pause
    exit /b 1
  )
)
node tiktok-bridge.mjs --user "%HANDLE%"
pause
