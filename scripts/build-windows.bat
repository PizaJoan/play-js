@echo off
rem Builds dist\windows\rust-runjs.exe with Docker.
setlocal
cd /d "%~dp0.." || exit /b 1
docker build --file docker/windows.Dockerfile --output dist/windows .
