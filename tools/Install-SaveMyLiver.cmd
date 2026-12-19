@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\install-windows.ps1" %*
if errorlevel 1 (
  echo SaveMyLiver installation failed.
  pause
  exit /b 1
)
echo SaveMyLiver installation completed.
pause
