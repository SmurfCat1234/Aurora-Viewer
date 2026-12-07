@echo off
where pwsh.exe >nul 2>nul
if errorlevel 1 (
  echo Install PowerShell 7, then open this launcher again.
  exit /b 1
)
pwsh.exe -NoProfile -File "%~dp0media-qa.ps1" %*
exit /b %ERRORLEVEL%
