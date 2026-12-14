@echo off
setlocal
set "SAVEMYLIVER_RESOURCE_ROOT=%~dp0resources"
"%~dp0runtime\python.exe" -X utf8 -B -m savemyliver %*
exit /b %ERRORLEVEL%
