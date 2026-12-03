@echo off
setlocal enableextensions
set "ROOT=%~1"
if "%ROOT%"=="" set "ROOT=%~dp0.."
for %%N in (dsh node pnpm) do (
  if exist "%ROOT%\resources\%%N.tgz" (
    if not exist "%ROOT%\resources\%%N" mkdir "%ROOT%\resources\%%N"
    "%SystemRoot%\System32\tar.exe" -xzf "%ROOT%\resources\%%N.tgz" -C "%ROOT%\resources\%%N"
    if errorlevel 1 exit /b 1
    del /q "%ROOT%\resources\%%N.tgz"
  )
)
exit /b 0
