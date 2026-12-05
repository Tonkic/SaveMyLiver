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
if /i "%~1"=="--check" (
    "%OD_ROOT%\.venv\Scripts\python.exe" -X utf8 "%TOOLS_DIR%yomori_onedragon_preflight.py" "%OD_ROOT%"
    exit /b %errorlevel%
)
if /i "%~1"=="--gui" (
    shift /1
    "%OD_ROOT%\.venv\Scripts\python.exe" -X utf8 "%TOOLS_DIR%yomori_elevated_exec.py" --cwd "%OD_ROOT%" --env "PYTHONPATH=%OD_ROOT%\src" -- "%OD_ROOT%\.venv\Scripts\python.exe" -X utf8 -m zzz_od.gui.app %1 %2 %3 %4 %5 %6 %7 %8 %9
    exit /b %errorlevel%
)
"%OD_ROOT%\.venv\Scripts\python.exe" -X utf8 "%TOOLS_DIR%yomori_elevated_exec.py" --cwd "%OD_ROOT%" --env "PYTHONPATH=%OD_ROOT%\src" -- "%OD_ROOT%\.venv\Scripts\python.exe" -X utf8 -m zzz_od.application.zzz_application_launcher %*
exit /b %errorlevel%
