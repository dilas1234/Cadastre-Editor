# ArcSDE connections on PRODUCTIONMC (10.10.10.6)

## The problem

ArcSDE 10.2.1 (Windows service `sde`, `giomgr` on port 5151) starts one `gsrvr.exe` per open
connection and allows **64** (`sde.SDE_server_config` `CONNECTIONS`). Aumentum's own service
(`ILS MultiCadastre Server`, shown as *AUMENTUM CADASTRE Server*, `DocSvr.exe`) opens one for its
web-service lookups and does not give it back. At 64, every UPIN lookup fails with
"Object reference not set to an instance of an object" and the Cadastre Editor on .11 pauses commits.
Seen 10 Nov, 18 Nov and 9 Dec 2026. On 10 Nov all 64 were user `SDE` from `PRODUCTIONMC` itself,
application-server connections.

The Registry on .5 calls the same web service to create jobs, so the leak is partly Aumentum's own
and cannot be fixed inside it. The permanent fix is in three parts:

1. **ArcSDE watchdog on .6** (section 2): every 10 minutes it frees only leaked connections, before
   they reach 64. Editors' connections are never touched. This is the part that keeps it fixed.
2. **The Cadastre Editor on .11 holds one Aumentum session and keeps it alive.** The 9 Dec dry run
   on .6 showed the 64 connections started 8 Dec at 11:02, 11:17, 11:32 … 16:47: every 15 minutes,
   in step with .11's duplicate-UPIN watch (started 10:17:57). Aumentum drops a session idle for
   under 15 minutes, so each watch run (and each commit after a quiet spell) signed in a new session,
   and each new session cost a connection. Now the session is used every 4 minutes
   (`keep_session_alive`, `CADASTRE_AUMENTUM_KEEPALIVE_SECS`), the health check never signs in,
   and every new session is logged on .11: `grep -a "Aumentum: signed in" server.log` should show
   about one per server start. More, with "the shared session failed (…)" before each, means the
   keepalive interval is still too long.
3. **TCP keepalive** (section 1), optional: the watchdog already frees connections whose program
   died. Keepalive alone would not stop the leak, since Aumentum's service is alive.

## The Aumentum defect

**Aumentum's job web service leaks one ArcSDE connection per session, and fails with a misleading
error when ArcSDE runs out.** Aumentum Cadastre 4.0.97.1 on PRODUCTIONMC: the web service
`/ApplicationServerAdmin/WebServices/LRSWebServices.asmx`, run by `ILS MultiCadastre Server`
(`DocSvr.exe`). The Registry (.5, job creation) and the Cadastre Editor (.11, UPIN checks) both call it.

What happens:

1. A client signs in (`Authenticate`) and makes a call that reads the geodatabase, e.g.
   `GetParcelAttributesByUPIN`. For that session Aumentum opens an ArcSDE workspace: one
   application-server connection, one `gsrvr.exe` on .6.
2. The connection is **never released**: not on `LogOut`, not when Aumentum drops the session
   after it was idle (under 15 minutes), and not when `ILS MultiCadastre Server` is restarted (the
   `gsrvr.exe` processes outlive it).
3. ArcSDE allows 64 connections (`CONNECTIONS` 64). After 64 sessions Aumentum cannot open a
   workspace. It does not report that: `DataModelHelper.Connect` → `SdeWorkspaceFactoryClass.Open`
   fails inside Aumentum and the SOAP call answers **"Object reference not set to an instance of an
   object"** (a .NET NullReferenceException). ArcSDE's own log, `sde_sde.log`, says *"Maximum
   number of connections to instance exceeded"*.
4. From then on every lookup fails, for every client, until the `gsrvr.exe` are killed.

Evidence:

| Date | What | Seen |
|---|---|---|
| 10 Nov 2026 | Cadastre health check: a new session and one lookup every minute | 64 connections in under 2 h; `SDE_process_information` 64 rows, all user `SDE` from `PRODUCTIONMC`, application-server; the stack trace above in `Server\Logs\Server.txt` (`tools/aumentum-inventory/aumentum-sdecheck.ps1`) |
| 18 Nov 2026 | Both services restarted | all 64 `gsrvr.exe` still running; only `taskkill /f /im gsrvr.exe` freed them, after which ArcSDE (`sde`) kept running and handed out new ones |
| 8–9 Dec 2026 | Cadastre UPIN watch every 15 min on one kept session | `gsrvr.exe` started 11:02, 11:17, 11:32 … 16:47 (in step with the watch, server started 10:17:57), others at irregular times; full by ~17:30 on 8 Dec; banner seen 9 Dec 15:31 |

Proven: one connection per new session; not released by sign-out or by restarting the service;
failure at 64 with "Object reference not set". Inferred from the 15-minute rhythm, not yet
confirmed: Aumentum drops a session idle for under 15 minutes. After PR #63 the Cadastre server
logs every new session (`Aumentum: signed in a new shared session (#n …)`); staying at `#1`
confirms it. Unknown: how much the Registry adds; the watchdog's logs will show it.

It cannot be fixed from outside Aumentum. The workarounds are below (the watchdog, one kept
session on .11) and in the banner text on .11 (`crates/cadastre-server/src/aumentum.rs`, `hint`).
For a vendor report: the steps above reproduce it with any SOAP client, about 64 sign-ins
with one lookup each.

## 1. Turn on TCP keepalive (once)

On 10 Nov `TCPKEEPALIVE` was `0` (off). Do this at a quiet time: step 4 restarts ArcSDE and
drops every connection (editors save and close ArcMap first).

1. Remote Desktop to 10.10.10.6 (`tools/aumentum-inventory/connect-production.sh`), open an
   **administrator** command prompt.
2. See the current value (prompts for the `sde` user's password):
   ```
   sdeconfig -o list -i sde -D sde -u sde | findstr /i "TCPKEEPALIVE CONNECTIONS"
   ```
   `sdeconfig` is in ArcSDE's `bin` folder (ArcGIS\ArcSDE\sqlexe\bin); `cd` there if it is not on PATH.
3. Turn it on:
   ```
   sdeconfig -o alter -v TCPKEEPALIVE=1 -i sde -D sde -u sde
   ```
   If `sdeconfig` is not available, the same change in SSMS, connected to
   `PRODUCTIONMC\PRODUCTIONMC` as an administrator:
   ```sql
   SELECT prop_name, num_prop_value, char_prop_value FROM sde.SDE_server_config WHERE prop_name = 'TCPKEEPALIVE';
   UPDATE sde.SDE_server_config SET num_prop_value = 1 WHERE prop_name = 'TCPKEEPALIVE';
   ```
4. ArcSDE reads its settings when it starts, so restart it, then Aumentum:
   ```
   taskkill /f /im gsrvr.exe
   sc stop sde
   sc start sde
   sc query sde
   sc stop "ILS MultiCadastre Server"
   sc start "ILS MultiCadastre Server"
   sc query "ILS MultiCadastre Server"
   ```
   Repeat the `start` / `query` pair until each says `RUNNING`.
5. Check: step 2 again shows `TCPKEEPALIVE  1`.
6. Optional: Windows waits **2 hours** of silence before its first keepalive probe. To find dead
   clients sooner, set it to 5 minutes (all programs on .6; needs a restart of .6):
   ```
   reg add HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters /v KeepAliveTime /t REG_DWORD /d 300000 /f
   ```

To undo: `sdeconfig -o alter -v TCPKEEPALIVE=0 ...` and restart as in step 4.

## 2. ArcSDE watchdog (scheduled task, every 10 minutes)

`tools/aumentum-inventory/arcsde-watchdog.ps1`, installed as the Windows scheduled task
**ArcSDE watchdog** (every 10 minutes, as SYSTEM). Each run it finds the program at the other end
of every `gsrvr.exe` connection and sorts it:

| Owner | Meaning | What the watchdog does |
|---|---|---|
| `docsvr` | Aumentum's service (`ILS MultiCadastre Server`) | at 48 or more connections in total: kills these and restarts the service |
| `dead` | no program at the other end any more | kills it once it is 30 min old |
| anything else (`ArcMap`, `remote 10.10.10.x`, ArcGIS Server) | in use | **never touched** |

If it cannot see any owner at all, it kills nothing, unless the total reaches 60 (every lookup
is about to fail): then the full reset (all `gsrvr.exe`, service restart).

On 9 Dec 2026 the first dry run on .6 saw no owner for any of the 64 (all `dead`): either they
really were abandoned, or netstat does not show the client this way. So far, then, the watchdog
acts as a full reset at 60. Once a day while it cannot see owners it saves the raw netstat lines
to `C:\Scripts\logs\arcsde-watchdog-netstat-YYYYMMDD.txt`, to improve the detection.

**Services stopped.** Before the connection check, each run makes sure the three services the UPIN
lookup depends on are Running, in dependency order: SQL Server (`MSSQL$PRODUCTIONMC`), ArcSDE
(`sde`), then Aumentum (`ILS MultiCadastre Server`). Aumentum stopped by itself with exit code 0 on
8 and 10 Dec 2026 (.11 showed "Aumentum Cadastre Server is not running" until someone ran
`sc start`); and on 21 Dec 2026 the lookup failed with "Underlying DBMS error … Connection not open
… `sde.sde.GDB_Items`", which is the ArcSDE→SQL link, so `sde` and SQL Server are watched too. For
any one found Stopped, the watchdog saves the last 2 days of Service Control Manager and Application
errors/warnings, plus the boot time, to `C:\Scripts\logs\service-stopped-<service>-YYYYMMDD-HHMM.txt`,
then starts it. Downtime is at most ~10 minutes. To stop one on purpose (maintenance), first create
`C:\Scripts\aumentum-maintenance` (`type nul > C:\Scripts\aumentum-maintenance`) and delete it
afterwards; otherwise the watchdog starts it again within 10 minutes. A Disabled service is left
alone. A service that is **Running but holding a dead DBMS link** (e.g. SQL bounced under it) is not
restarted automatically — that would drop editors' connections; TCP keepalive (§1) and the gsrvr
sweep clear stale connections, and an admin restarts `sde`/Aumentum if the link itself is dead.

Log: one line per run (`gsrvr 23 (docsvr 19, ArcMap 3, dead 1)`), plus every action, in
`C:\Scripts\logs\arcsde-watchdog-YYYYMMDD.log`, kept 90 days.

### Install (once)

Inside a Remote Desktop session on .6, administrator prompt, **while someone has ArcMap open**:
```
\\tsclient\inventory\install-arcsde-watchdog.cmd
```
It copies the script to `C:\Scripts`, does a dry run listing every connection and its owner, and
waits. Check that the ArcMap user's connections show as `ArcMap` (or their PC's address), not
`dead` or `docsvr`, then press a key to install. If they show wrongly, close the window and send
the list: the owner detection needs adjusting before it may kill anything.

Check: `schtasks /query /tn "ArcSDE watchdog" /v /fo list`. Remove:
`schtasks /delete /tn "ArcSDE watchdog" /f`. Settings (`-Threshold 48`, `-LastResort 60`,
`-DeadMinutes 30`) are parameters of the script.

Notes:
- A restart of `ILS MultiCadastre Server` is a few seconds without Aumentum lookups; the
  Cadastre Editor on .11 signs in afresh by itself.
- Tested against simulated connection lists in PowerShell 7 (Docker), with Windows' `kill`
  alias added: the first version called its function `Kill`, which Windows PowerShell runs as
  `Stop-Process` (seen in the 9 Dec dry run on .6; nothing was stopped).
