@echo off
setlocal DisableDelayedExpansion
"%~dp0savemyliver.exe" install >nul
if errorlevel 1 (
  echo PI registration failed. Check the error above.
  pause
  exit /b 1
)
echo SaveMyLiver installed. Restart PI to load the tools.
pause
