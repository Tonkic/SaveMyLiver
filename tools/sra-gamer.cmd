@echo off
setlocal
set "TOOLS_DIR=%~dp0"
for %%I in ("%TOOLS_DIR%..\third_party\SRA") do set "SRA_ROOT=%%~fI"
if not exist "%SRA_ROOT%\main.py" (
    echo SRA is not checked out under third_party\SRA. 1>&2
    exit /b 2
)
if not exist "%SRA_ROOT%\.venv\Scripts\python.exe" (
    echo Install the locked SRA environment before starting the app. 1>&2
    exit /b 2
)
cd /d "%SRA_ROOT%" || exit /b 2
call "%TOOLS_DIR%_resolve_venv_python.cmd" "%SRA_ROOT%\.venv"
set "SKIP_ELEVATE=0"
fltmc >nul 2>&1
if not errorlevel 1 set "SKIP_ELEVATE=1"
for %%A in (%*) do (
    if /i "%%~A"=="--check" set "SKIP_ELEVATE=1"
    if /i "%%~A"=="--export-tasks-from" set "SKIP_ELEVATE=1"
)
if "%SKIP_ELEVATE%"=="1" goto :run_direct
"%PY_EXE%" -X utf8 "%TOOLS_DIR%yomori_elevated_exec.py" --cwd "%SRA_ROOT%" -- "%VENV_PY%" -X utf8 "%TOOLS_DIR%yomori_sra_runner.py" --sra-root "%SRA_ROOT%" %*
exit /b %errorlevel%

:run_direct
"%PY_EXE%" -X utf8 "%TOOLS_DIR%yomori_sra_runner.py" --sra-root "%SRA_ROOT%" %*
exit /b %errorlevel%
