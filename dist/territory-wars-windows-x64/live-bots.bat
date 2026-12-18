@echo off
REM Copyright 2026 Online Tech Support LLC
start "" "%~dp0territory-wars.exe" --bots
timeout /t 2 /nobreak >nul
call "%~dp0go-live.bat"
