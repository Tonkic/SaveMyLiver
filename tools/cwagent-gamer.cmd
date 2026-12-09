@echo off
setlocal
set "TOOLS_DIR=%~dp0"
for %%I in ("%TOOLS_DIR%..\third_party\hsr-currency-wars-agent") do set "CW_ROOT=%%~fI"
if not exist "%CW_ROOT%\pyproject.toml" (
    echo hsr-currency-wars-agent is not checked out under third_party\hsr-currency-wars-agent. 1>&2
    exit /b 2
)
if not exist "%CW_ROOT%\.venv\Scripts\python.exe" (
    echo Install the locked hsr-currency-wars-agent environment before starting the app. 1>&2
    exit /b 2
)
cd /d "%CW_ROOT%" || exit /b 2
call "%TOOLS_DIR%_resolve_venv_python.cmd" "%CW_ROOT%\.venv"
"%PY_EXE%" -X utf8 -c "import cwagent, rapidocr, vgamepad, mcp" >nul 2>&1
if errorlevel 1 (
    echo The locked hsr-currency-wars-agent environment is incomplete. 1>&2
    exit /b 2
)
if /i "%~1"=="--check" goto :run_check
set "IS_ADMIN=0"
fltmc >nul 2>&1
if not errorlevel 1 set "IS_ADMIN=1"
if "%~1"=="" goto :run_serve
if "%IS_ADMIN%"=="1" goto :run_args_direct
"%PY_EXE%" -X utf8 "%TOOLS_DIR%yomori_elevated_exec.py" --cwd "%CW_ROOT%" -- "%VENV_PY%" -X utf8 -m cwagent %*
exit /b %errorlevel%

:run_check
"%PY_EXE%" -X utf8 -m cwagent knowledge stats
exit /b %errorlevel%

:run_serve
if "%IS_ADMIN%"=="1" goto :run_serve_direct
"%PY_EXE%" -X utf8 "%TOOLS_DIR%yomori_elevated_exec.py" --cwd "%CW_ROOT%" -- "%VENV_PY%" -X utf8 -m cwagent serve
exit /b %errorlevel%

:run_serve_direct
"%PY_EXE%" -X utf8 -m cwagent serve
exit /b %errorlevel%

:run_args_direct
"%PY_EXE%" -X utf8 -m cwagent %*
exit /b %errorlevel%
