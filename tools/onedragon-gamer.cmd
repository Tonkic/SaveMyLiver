@echo off
setlocal
set "TOOLS_DIR=%~dp0"
for %%I in ("%TOOLS_DIR%..\third_party\OneDragon") do set "OD_ROOT=%%~fI"
if not exist "%OD_ROOT%\src\zzz_od\application\zzz_application_launcher.py" (
    echo OneDragon is not checked out under third_party\OneDragon. 1>&2
    exit /b 2
)
if not exist "%OD_ROOT%\.venv\Scripts\python.exe" (
    echo Install the locked OneDragon environment before starting the app. 1>&2
    exit /b 2
)
set "PYTHONPATH=%OD_ROOT%\src"
cd /d "%OD_ROOT%" || exit /b 2
call "%TOOLS_DIR%_resolve_venv_python.cmd" "%OD_ROOT%\.venv"
if /i "%~1"=="--check" goto :run_check
set "IS_ADMIN=0"
fltmc >nul 2>&1
if not errorlevel 1 set "IS_ADMIN=1"
if /i "%~1"=="--gui" goto :run_gui
if "%IS_ADMIN%"=="1" goto :run_cli_direct
"%PY_EXE%" -X utf8 "%TOOLS_DIR%yomori_elevated_exec.py" --cwd "%OD_ROOT%" --env "PYTHONPATH=%OD_ROOT%\src" -- "%VENV_PY%" -X utf8 -m zzz_od.application.zzz_application_launcher %*
exit /b %errorlevel%

:run_check
"%PY_EXE%" -X utf8 "%TOOLS_DIR%yomori_onedragon_preflight.py" "%OD_ROOT%"
exit /b %errorlevel%

:run_gui
shift /1
if "%IS_ADMIN%"=="1" goto :run_gui_direct
"%PY_EXE%" -X utf8 "%TOOLS_DIR%yomori_elevated_exec.py" --cwd "%OD_ROOT%" --env "PYTHONPATH=%OD_ROOT%\src" -- "%VENV_PY%" -X utf8 -m zzz_od.gui.app %1 %2 %3 %4 %5 %6 %7 %8 %9
exit /b %errorlevel%

:run_gui_direct
"%PY_EXE%" -X utf8 -m zzz_od.gui.app %1 %2 %3 %4 %5 %6 %7 %8 %9
exit /b %errorlevel%

:run_cli_direct
"%PY_EXE%" -X utf8 -m zzz_od.application.zzz_application_launcher %*
exit /b %errorlevel%
