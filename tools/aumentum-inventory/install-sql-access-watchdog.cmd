@echo off
rem Installs the "SQL access watchdog" on the Registry server (10.10.10.5): daily at 00:30, and 2 minutes
rem after every boot, as SYSTEM. Keeps SQL Server (TCP 1433) reachable when .5 loses the domain.
rem Run from an ADMIN prompt inside the Remote Desktop session:  \\tsclient\inventory\install-sql-access-watchdog.cmd
rem The script is copied to C:\Scripts first: \\tsclient only exists while someone is connected.

net session >nul 2>&1 || (echo Run this from an ADMINISTRATOR prompt. & exit /b 1)
if not exist C:\Scripts mkdir C:\Scripts
copy /y "%~dp0sql-access-watchdog.ps1" C:\Scripts\sql-access-watchdog.ps1 || (echo Copy failed. & exit /b 1)

echo.
echo === Dry run: what it sees right now (changes nothing) ===
powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\Scripts\sql-access-watchdog.ps1 -DryRun
echo.
echo Check the lines above: network DomainAuthenticated, a SQL Server service Running, port 1433
echo listening. If they look right, press a key to install. If not, close this window and send them.
pause

schtasks /create /f /tn "SQL access watchdog" /sc daily /st 00:30 /ru SYSTEM /rl HIGHEST ^
  /tr "powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\Scripts\sql-access-watchdog.ps1" || exit /b 1
schtasks /create /f /tn "SQL access watchdog (startup)" /sc onstart /delay 0002:00 /ru SYSTEM /rl HIGHEST ^
  /tr "powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\Scripts\sql-access-watchdog.ps1" || exit /b 1

echo.
echo Installed: daily at 00:30, and 2 minutes after every boot.
echo Run now:   schtasks /run /tn "SQL access watchdog"
echo Check it:  schtasks /query /tn "SQL access watchdog" /v /fo list
echo Logs:      C:\Scripts\logs\sql-access-YYYYMMDD.log
echo Remove:    schtasks /delete /tn "SQL access watchdog" /f
echo            schtasks /delete /tn "SQL access watchdog (startup)" /f
