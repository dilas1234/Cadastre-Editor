@echo off
REM ADMIN PRIVILEGE COMPARISON on this server. READ-ONLY: changes nothing.
REM Default compares Administrator with jdalyop. Other accounts:
REM   RUN-ME-ADMIN-COMPARE.cmd someuser otheruser
REM   RUN-ME-ADMIN-COMPARE.cmd Administrator "Juliana Dalyop"     (names with a space: quote them)
REM If an account is not found, the report lists accounts with a similar name.
REM Right-click > Run as administrator (the user-rights section needs elevation).
REM Run it on each server that matters: REGISTRY (.5), .6, PRODUCTION (.2, the domain controller).
REM Output: lrs-capture\admin-compare-<A>-<B>-<COMPUTER>.txt next to this file.
set "A=%~1"
set "B=%~2"
if "%A%"=="" set A=Administrator
if "%B%"=="" set /p "B=Account to compare with %A% (logon name, e.g. JulianaDalyop): "
if "%B%"=="" set B=jdalyop
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0admin-compare.ps1" -A "%A%" -B "%B%" -OutDir "%~dp0."
echo.
echo Finished. If you ran this from C:\Temp, copy lrs-capture\admin-compare-*.txt to \\tsclient\inventory\lrs-capture and tell Claude.
pause
