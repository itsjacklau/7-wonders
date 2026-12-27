@echo off
cd /d "%~dp0"
if not exist seven-wonders.exe echo Extract the whole zip file first, then open this file again. & pause & exit /b
seven-wonders.exe --lan --open
if errorlevel 1 pause
