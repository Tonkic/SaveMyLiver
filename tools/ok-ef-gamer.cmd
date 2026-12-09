@echo off
setlocal
set "TOOLS_DIR=%~dp0"
for %%I in ("%TOOLS_DIR%..\third_party\OK-EF") do set "OK_EF_ROOT=%%~fI"
if not exist "%OK_EF_ROOT%\main.py" (
    echo OK-EF is not checked out under third_party\OK-EF. 1>&2
    exit /b 2
)
if not exist "%OK_EF_ROOT%\.venv\Scripts\python.exe" (
    echo Install the locked OK-EF environment before starting the app. 1>&2
    exit /b 2
)
cd /d "%OK_EF_ROOT%" || exit /b 2
call "%TOOLS_DIR%_resolve_venv_python.cmd" "%OK_EF_ROOT%\.venv"
"%PY_EXE%" -X utf8 "%TOOLS_DIR%yomori_okef_runner.py" --okef-root "%OK_EF_ROOT%" %*
exit /b %errorlevel%
