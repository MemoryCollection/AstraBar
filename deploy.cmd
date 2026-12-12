@echo off
REM AstraBar build / deploy.
REM
REM   deploy.cmd            -> debug build ONLY. Nothing is deployed, nothing running is touched.
REM                            Test by launching target\debug\astrabar.exe (config falls back to
REM                            the repo-root data\ dir while running from target\).
REM   deploy.cmd release    -> release build, then replace D:\AstraBar\*.exe.
REM                            Only run this when a real release is explicitly requested.
REM
REM Hard rules:
REM   * D:\AstraBar holds the RELEASE build and the user's real credentials in data\.
REM     DEBUG builds must never be copied there.
REM   * D:\AstraBar\data is never deleted or overwritten; only the six exe files
REM     and README.txt get replaced.
REM   * Build happens before the running instance is stopped, so a failed build
REM     never interrupts a working desktop.
setlocal
cd /d "%~dp0"

set "DEST=D:\AstraBar"
set "PROFILE=%~1"
if "%PROFILE%"=="" set "PROFILE=debug"

if /i "%PROFILE%"=="debug" goto :debug
if /i "%PROFILE%"=="release" goto :release
echo Unknown profile "%PROFILE%"
echo Usage: deploy.cmd [debug^|release]
exit /b 2

REM ---------------------------------------------------------------- debug
:debug
echo ============================================================
echo  AstraBar build  profile=debug  (build only, no deploy)
echo ============================================================
echo.
cargo build --workspace
if errorlevel 1 goto :fail
echo.
echo Done. Debug binaries are in target\debug -- %DEST% was NOT touched.
echo.
echo   Test:  target\debug\astrabar.exe
echo   Note:  quit the installed release build first (Ctrl+Alt+O); both share
echo          the IPC port 27391 and the instance lock.
echo.
exit /b 0

REM -------------------------------------------------------------- release
:release
echo ============================================================
echo  AstraBar deploy  profile=release  dest=%DEST%
echo ============================================================
echo.

echo [1/4] cargo build --release --workspace
cargo build --release --workspace
if errorlevel 1 goto :fail
echo.

echo [2/4] verify target\release
for %%f in (
    astrabar.exe
    astrabar-guard.exe
    astrabar-mail-watch.exe
    astrabar-settings.exe
    astrabar-quick-panel.exe
    astrabar-mail-app.exe
) do (
    if not exist "target\release\%%f" (
        echo   missing target\release\%%f
        goto :fail
    )
    echo   %%f ok
)
echo.

echo [3/4] stop running instance
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\stop-astrabar.ps1"
if errorlevel 1 (
    echo   ERROR: some processes survived, binaries are still locked. Aborted.
    echo   Nothing was replaced.
    exit /b 1
)
echo.

echo [4/4] replace exe in %DEST%
if not exist "%DEST%" mkdir "%DEST%"
if not exist "%DEST%\data" mkdir "%DEST%\data"
for %%f in (
    astrabar.exe
    astrabar-guard.exe
    astrabar-mail-watch.exe
    astrabar-settings.exe
    astrabar-quick-panel.exe
    astrabar-mail-app.exe
) do (
    copy /y "target\release\%%f" "%DEST%\%%f" >nul
    if errorlevel 1 (
        echo   copy failed: %%f
        goto :fail
    )
    echo   %%f
)
if exist "docs\release-notes.txt" (
    copy /y "docs\release-notes.txt" "%DEST%\README.txt" >nul
    echo   README.txt
) else (
    echo   docs\release-notes.txt not found, skipped
)

echo.
echo Done (release). %DEST% now contains:
dir /b "%DEST%"
echo.
exit /b 0

:fail
echo.
echo BUILD FAILED - nothing was deployed, the running instance was not touched.
exit /b 1
