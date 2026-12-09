@echo off
rem Resolve <venv_dir>\pyvenv.cfg home\python.exe to bypass Windows venvlauncher.exe shim.
rem Caller must run under setlocal; sets VENV_PY, PY_EXE, and __PYVENV_LAUNCHER__.
for %%I in ("%~1") do set "_VENV_DIR=%%~fI"
set "VENV_PY=%_VENV_DIR%\Scripts\python.exe"
set "PY_EXE=%VENV_PY%"
set "__PYVENV_LAUNCHER__="
if not exist "%_VENV_DIR%\pyvenv.cfg" goto :_done
for /f "usebackq tokens=1,* delims==" %%A in ("%_VENV_DIR%\pyvenv.cfg") do call :_try_home "%%~A" "%%~B"
:_done
set "_VENV_DIR="
set "_KEY="
set "_HOME="
set "_CAND="
exit /b 0

:_try_home
set "_KEY="
for /f "tokens=1,2" %%K in ("%~1") do (
    if /i "%%K"=="home" if "%%L"=="" set "_KEY=home"
)
if not "%_KEY%"=="home" exit /b 0
for /f "tokens=*" %%V in ("%~2") do call :_apply_home "%%~V"
exit /b 0

:_apply_home
set "_HOME=%~1"
if "%_HOME%"=="" exit /b 0
pushd "%_VENV_DIR%" >nul 2>&1 || exit /b 0
for %%I in ("%_HOME%\python.exe") do set "_CAND=%%~fI"
popd >nul 2>&1
if not exist "%_CAND%" exit /b 0
if /i "%_CAND%"=="%VENV_PY%" exit /b 0
set "PY_EXE=%_CAND%"
set "__PYVENV_LAUNCHER__=%VENV_PY%"
exit /b 0
