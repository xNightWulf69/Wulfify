@echo off
setlocal
rem Builds Wulfify and copies it to its own folder, so this source folder can be deleted at any time,
rem even while Wulfify is running. Adds a Start menu shortcut (and a desktop one if you want).
rem Your library, playlists and settings live in Wulfify's data folder and are not touched.

cd /d "%~dp0"
set "DEST=%LOCALAPPDATA%\Programs\Wulfify"

echo Building Wulfify (release)...
cargo build --release
if errorlevel 1 (
    echo.
    echo The build failed. Nothing was installed.
    pause
    exit /b 1
)

tasklist /FI "IMAGENAME eq Wulfify.exe" 2>nul | find /I "Wulfify.exe" >nul
if not errorlevel 1 (
    echo.
    echo Wulfify is running. Close it ^(right-click the tray icon, Quit^), then press a key.
    pause >nul
)

if not exist "%DEST%" mkdir "%DEST%"
copy /Y "target\release\Wulfify.exe" "%DEST%\Wulfify.exe" >nul
if errorlevel 1 (
    echo.
    echo Could not copy the new version. Make sure Wulfify is closed and run this again.
    pause
    exit /b 1
)

powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$s = (New-Object -ComObject WScript.Shell).CreateShortcut([Environment]::GetFolderPath('Programs') + '\Wulfify.lnk');" ^
  "$s.TargetPath = '%DEST%\Wulfify.exe'; $s.WorkingDirectory = '%DEST%'; $s.Save()"

choice /C YN /M "Add a desktop shortcut too"
if errorlevel 2 goto done
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$s = (New-Object -ComObject WScript.Shell).CreateShortcut([Environment]::GetFolderPath('Desktop') + '\Wulfify.lnk');" ^
  "$s.TargetPath = '%DEST%\Wulfify.exe'; $s.WorkingDirectory = '%DEST%'; $s.Save()"

:done
echo.
echo Installed to %DEST%\Wulfify.exe
echo Start it from the Start menu. You can delete this source folder whenever you like.
choice /C YN /M "Start Wulfify now"
if errorlevel 2 exit /b 0
start "" "%DEST%\Wulfify.exe"
exit /b 0
