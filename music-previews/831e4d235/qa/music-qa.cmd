@echo off
pwsh -NoProfile -File "%~dp0music-qa.ps1" -Mode menu %*
if errorlevel 1 pause
