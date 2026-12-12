@echo off
REM AstraBar release packaging.
REM   build all workspace targets (release) -> collect 6 exe into dist\
REM   daily development build still outputs to target\release as usual.
setlocal
cd /d "%~dp0"

echo [1/4] cargo build --release --workspace
cargo build --release --workspace
if errorlevel 1 goto :fail

echo [2/4] collect exe into dist\
if not exist dist mkdir dist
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
    copy /y "target\release\%%f" "dist\%%f" >nul
    if errorlevel 1 goto :fail
    echo   %%f
)

echo [3/4] prepare runtime data dir (empty, no credentials)
if not exist "dist\data" mkdir "dist\data"

echo [4/4] copy release notes
if exist "docs\release-notes.txt" (
    copy /y "docs\release-notes.txt" "dist\README.txt" >nul
    echo   README.txt
)

echo.
echo Done. dist\ content:
dir /b dist
echo.
exit /b 0

:fail
echo.
echo BUILD FAILED - nothing was published.
exit /b 1
