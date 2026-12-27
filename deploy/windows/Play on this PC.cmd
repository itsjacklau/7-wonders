@echo off
cd /d "%~dp0"
if not exist seven-wonders.exe echo Extract the whole zip file first, then open this file again. & pause & exit /b
curl -fs http://127.0.0.1:4173/ | findstr /c:"<title>7 Wonders" >nul && start "" http://127.0.0.1:4173/ && exit /b
seven-wonders.exe --open
if errorlevel 1 pause
