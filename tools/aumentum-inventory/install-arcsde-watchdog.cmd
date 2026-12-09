@echo off
rem Installs the "ArcSDE watchdog" scheduled task on PRODUCTIONMC (10.10.10.6): every 10 minutes, as SYSTEM.
rem Run from an ADMIN prompt inside the Remote Desktop session:  \\tsclient\inventory\install-arcsde-watchdog.cmd
rem The script is copied to C:\Scripts first: \\tsclient only exists while someone is connected.
rem See docs\aumentum-arcsde-connections.md.

net session >nul 2>&1 || (echo Run this from an ADMINISTRATOR prompt. & exit /b 1)
if not exist C:\Scripts mkdir C:\Scripts
copy /y "%~dp0arcsde-watchdog.ps1" C:\Scripts\arcsde-watchdog.ps1 || (echo Copy failed. & exit /b 1)
schtasks /delete /tn "ArcSDE nightly reset" /f >nul 2>&1

echo.
echo === Dry run: who owns each ArcSDE connection right now (changes nothing) ===
powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\Scripts\arcsde-watchdog.ps1 -DryRun
echo.
echo Check the list above: anyone editing in ArcMap now must show as owner ArcMap (or their PC's
echo address), NOT as "dead" or "docsvr". If so, press a key to install. If not, close this window
echo and send the list.
pause

schtasks /create /f /tn "ArcSDE watchdog" /sc minute /mo 10 /ru SYSTEM /rl HIGHEST ^
  /tr "powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\Scripts\arcsde-watchdog.ps1" || exit /b 1

echo.
echo Installed: runs every 10 minutes.
echo Check it:   schtasks /query /tn "ArcSDE watchdog" /v /fo list
echo Logs:       C:\Scripts\logs\arcsde-watchdog-YYYYMMDD.log
echo Remove it:  schtasks /delete /tn "ArcSDE watchdog" /f
