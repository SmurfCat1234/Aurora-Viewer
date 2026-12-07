@echo off
setlocal
if "%~1"=="" title Aurora Music QA Launcher
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0music-qa.ps1" %*
set "qa_exit=%errorlevel%"
if not "%qa_exit%"=="0" if "%~1"=="" pause
exit /b %qa_exit%
