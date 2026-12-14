@echo off
setlocal
cd /d "%~dp0"

where bun >nul 2>nul
if errorlevel 1 (
  echo [WarmDisplay] Bun is required: https://bun.sh
  exit /b 1
)

echo [WarmDisplay] Installing dependencies...
call bun install
if errorlevel 1 exit /b 1

echo [WarmDisplay] Building the application and installer...
call bun scripts\tauri.mjs build --bundles nsis
if errorlevel 1 (
  echo [WarmDisplay] Installer build failed; continuing with the portable executable.
)

REM The installer build runs the frontend build last, which empties dist/, so
REM copy the portable executable only after that step completes.
if not exist "dist" mkdir "dist"
copy /Y "src-tauri\target\release\warm-display.exe" "dist\WarmDisplay.exe" >nul
if errorlevel 1 (
  echo [WarmDisplay] Could not copy the portable executable.
  exit /b 1
)

echo.
echo [WarmDisplay] Portable: dist\WarmDisplay.exe
for %%F in ("src-tauri\target\release\bundle\nsis\*-setup.exe") do (
  if exist "%%~fF" echo [WarmDisplay] Installer: %%~fF
)
echo [WarmDisplay] Done.
endlocal
