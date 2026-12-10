<#
  ARCSDE WATCHDOG - runs on PRODUCTIONMC (10.10.10.6) every 10 minutes as SYSTEM, from the scheduled
  task "ArcSDE watchdog" (install-arcsde-watchdog.cmd). See docs/aumentum-arcsde-connections.md.

  Why: ArcSDE allows 64 connections (one gsrvr.exe each). Aumentum's own service (ILS MultiCadastre
  Server, DocSvr.exe) opens one for web-service lookups (the Registry's jobs, the Cadastre Editor's
  UPIN checks) and never gives it back; connections of programs that died also stay. At 64 every
  UPIN lookup fails with "Object reference not set" (10 Nov, 18 Nov, 9 Dec 2026).

  First, if ILS MultiCadastre Server is Stopped (it stops by itself, exit code 0, 8 and 10 Dec 2026),
  it saves the recent System/Application events to C:\Scripts\logs\aumentum-stopped-*.txt and starts
  it, unless C:\Scripts\aumentum-maintenance exists (create it while stopping it on purpose).

  Every run it sorts each gsrvr.exe by the program at the other end of its connection:
    docsvr   Aumentum's service                      - the leak
    dead     no program at the other end any more    - left by a crash
    <name>   any other program (ArcMap, ArcGIS Server, a PC) - in use, NEVER touched
  and then:
    - kills "dead" ones older than -DeadMinutes (what ArcSDE's TCP keepalive would do);
    - at -Threshold or more in total: kills the "docsvr" ones and restarts ILS MultiCadastre
      Server (it hands out fresh connections after), so it never reaches 64;
    - only if it cannot tell owners apart (every connection "dead") and the total reaches
      -LastResort: the old full reset (all gsrvr.exe + service restart), since every lookup is
      about to fail anyway.
  One line per run, plus details when it acts, in C:\Scripts\logs\arcsde-watchdog-YYYYMMDD.log
  (kept 90 days). -DryRun: decide and log, change nothing.
#>
param(
  [int]$Threshold = 48,
  [int]$LastResort = 60,
  [int]$DeadMinutes = 30,
  [switch]$DryRun,
  [string]$LogDir = 'C:\Scripts\logs',
  [string]$Service = 'ILS MultiCadastre Server'
)
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Path $LogDir -Force | Out-Null
$log = Join-Path $LogDir ("arcsde-watchdog-{0}.log" -f (Get-Date -Format 'yyyyMMdd'))
function Log([string]$s) { $line = "{0}  {1}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $s; Write-Host $line; $line | Out-File $log -Append -Encoding UTF8 }
function Svc { Get-WmiObject Win32_Service -Filter ("Name='{0}'" -f $Service) }
function WaitState([string]$want, [int]$secs) {
  for ($i = 0; $i -lt $secs; $i += 5) { if ((Svc).State -eq $want) { return $true }; Start-Sleep 5 }
  return ((Svc).State -eq $want)
}
# Not named Kill: on Windows PowerShell `kill` is an alias of Stop-Process, and aliases win over
# functions (9 Dec 2026: the dry run called Stop-Process).
function Free-Gsrvr([object[]]$list, [string]$why) {
  foreach ($g in $list) {
    Log ("  kill gsrvr PID {0} ({1}, started {2:yyyy-MM-dd HH:mm}) - {3}" -f $g.Pid, $g.Owner, $g.Start, $why)
    if (-not $DryRun) { & taskkill /f /pid $g.Pid 2>&1 | Out-Null }
  }
}
function RestartService {
  if ($DryRun) { Log "  DRY RUN: would restart '$Service'"; return }
  Log "  restarting '$Service' ..."
  & sc.exe stop "$Service" 2>&1 | Out-Null
  if (-not (WaitState 'Stopped' 120)) {
    $p = (Svc).ProcessId
    Log "  still '$((Svc).State)' after 120 s; killing its process (PID $p)"
    if ($p) { & taskkill /f /pid $p 2>&1 | Out-Null }
    WaitState 'Stopped' 30 | Out-Null
  }
  for ($try = 1; $try -le 3; $try++) {
    & sc.exe start "$Service" 2>&1 | Out-Null
    if (WaitState 'Running' 120) { break }
  }
  Log ("  '$Service' is {0}" -f (Svc).State)
}

# --- Aumentum service down? --------------------------------------------------------------------
# It sometimes stops by itself with exit code 0 (8 and 10 Dec 2026), leaving .11 showing "Aumentum
# Cadastre Server is not running" until someone runs sc start. Start it again, but first save what
# the event logs say, to find out why. An admin who stops it on purpose creates the file
# C:\Scripts\aumentum-maintenance (delete it afterwards) and the watchdog leaves it stopped.
$svc = Svc
if ($svc -and $svc.State -eq 'Stopped' -and $svc.StartMode -ne 'Disabled') {
  if (Test-Path 'C:\Scripts\aumentum-maintenance') {
    Log "'$Service' is Stopped; C:\Scripts\aumentum-maintenance exists, so left stopped."
  } else {
    Log ("'$Service' is Stopped (exit code {0}); starting it." -f $svc.ExitCode)
    $ev = Join-Path $LogDir ("aumentum-stopped-{0}.txt" -f (Get-Date -Format 'yyyyMMdd-HHmm'))
    $boot = [Management.ManagementDateTimeConverter]::ToDateTime((Get-WmiObject Win32_OperatingSystem).LastBootUpTime)
    "Found stopped: $(Get-Date)   exit code: $($svc.ExitCode)   last boot: $boot" | Out-File $ev -Encoding UTF8
    "`r`n--- Service Control Manager, last 2 days ---" | Out-File $ev -Append -Encoding UTF8
    Get-EventLog System -Source 'Service Control Manager' -After (Get-Date).AddDays(-2) -ErrorAction SilentlyContinue |
      Where-Object { $_.Message -match 'MultiCadastre|AUMENTUM|ArcSde|sde\b|MSSQL|SQL Server' } |
      Format-List TimeGenerated, EventID, EntryType, Message | Out-File $ev -Append -Encoding UTF8 -Width 300
    "`r`n--- Application errors and warnings, last 2 days ---" | Out-File $ev -Append -Encoding UTF8
    Get-EventLog Application -EntryType Error, Warning -After (Get-Date).AddDays(-2) -ErrorAction SilentlyContinue |
      Select-Object -First 100 |
      Format-List TimeGenerated, Source, EventID, EntryType, Message | Out-File $ev -Append -Encoding UTF8 -Width 300
    Log "  event logs saved to $ev"
    if ($DryRun) { Log "  DRY RUN: would start '$Service'" }
    else {
      for ($try = 1; $try -le 3; $try++) {
        & sc.exe start "$Service" 2>&1 | Out-Null
        if (WaitState 'Running' 120) { break }
      }
      Log ("  '$Service' is {0}" -f (Svc).State)
    }
  }
}

# --- Who owns each gsrvr.exe -------------------------------------------------------------------
$procs = @(Get-Process -Name gsrvr -ErrorAction SilentlyContinue)
$names = @{}; Get-Process | ForEach-Object { $names[$_.Id] = $_.ProcessName }
# netstat -ano: TCP  local  remote  ESTABLISHED  pid
$conns = @(netstat -ano -p TCP | ForEach-Object { $f = $_.Trim() -split '\s+'; if ($f.Count -ge 5 -and $f[3] -eq 'ESTABLISHED') { New-Object PSObject -Property @{ Local = $f[1]; Remote = $f[2]; Pid = [int]$f[4] } } })
$byLocal = @{}; foreach ($c in $conns) { $byLocal[$c.Local] = $c.Pid }
$myIps = @('127.0.0.1') + @(Get-WmiObject Win32_NetworkAdapterConfiguration -Filter 'IPEnabled=TRUE' | ForEach-Object { $_.IPAddress } | Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' })
$docsvrPid = (Svc).ProcessId

$gs = foreach ($p in $procs) {
  # gsrvr's own connections other than to SQL Server (1433) lead to its client.
  $peers = @($conns | Where-Object { $_.Pid -eq $p.Id -and $_.Remote -notmatch ':1433$' } | ForEach-Object { $_.Remote })
  $owner = 'dead'
  foreach ($r in $peers) {
    $ip = $r -replace ':\d+$', ''
    if ($myIps -notcontains $ip) { $owner = "remote $ip"; break }       # a program on another machine
    if ($byLocal.ContainsKey($r)) {                                       # a program on this machine
      $cp = $byLocal[$r]
      $owner = if ($cp -eq $docsvrPid) { 'docsvr' } elseif ($names.ContainsKey($cp)) { $names[$cp] } else { "pid $cp" }
      break
    }
  }
  New-Object PSObject -Property @{ Pid = $p.Id; Start = $p.StartTime; Owner = $owner }
}
$gs = @($gs)
$summary = ($gs | Group-Object Owner | Sort-Object Count -Descending | ForEach-Object { "$($_.Name) $($_.Count)" }) -join ', '
Log ("gsrvr {0}{1}{2}" -f $gs.Count, $(if ($summary) { " ($summary)" }), $(if ($DryRun) { '  [dry run]' }))
if ($DryRun) { $gs | Sort-Object Start | ForEach-Object { Log ("  gsrvr PID {0,-6} started {1:yyyy-MM-dd HH:mm}  owner {2}" -f $_.Pid, $_.Start, $_.Owner) } }

# --- Act ---------------------------------------------------------------------------------------
$cut = (Get-Date).AddMinutes(-$DeadMinutes)
$dead = @($gs | Where-Object { $_.Owner -eq 'dead' })
$docsvr = @($gs | Where-Object { $_.Owner -eq 'docsvr' })
# "dead" is only believed when some connection's owner WAS found: if none was, owners cannot be
# seen at all (live editors would look dead too), so nothing is killed until the last resort.
if ($gs.Count -gt 0 -and $dead.Count -eq $gs.Count) {
  if ($gs.Count -lt $LastResort) { Log "  (no owner could be seen; nothing killed below $LastResort)" }
  $dead = @()
  # Once a day, what netstat shows for the oldest gsrvr and for ArcSDE's port, to improve this.
  $seen = Join-Path $LogDir ("arcsde-watchdog-netstat-{0}.txt" -f (Get-Date -Format 'yyyyMMdd'))
  if (-not (Test-Path $seen)) {
    $oldest = ($gs | Sort-Object Start | Select-Object -First 1).Pid
    "gsrvr PIDs: $(($gs | ForEach-Object { $_.Pid }) -join ' ')`r`ndocsvr PID: $docsvrPid`r`n--- netstat -ano lines for the oldest gsrvr ($oldest), port 5151, and docsvr:" | Out-File $seen -Encoding UTF8
    netstat -ano | Where-Object { $_ -match "\s$oldest\s*$" -or $_ -match ':5151\s' -or $_ -match "\s$docsvrPid\s*$" } | Out-File $seen -Append -Encoding UTF8
    Log "  netstat details saved to $seen"
  }
}

if ($gs.Count -ge $LastResort -and $dead.Count -eq 0 -and $docsvr.Count -eq 0) {
  Log "LAST RESORT: $($gs.Count) connections and no owner could be told apart; full reset."
  Free-Gsrvr $gs 'last resort'
  RestartService
} elseif ($gs.Count -ge $Threshold) {
  Log "At $($gs.Count) (threshold $Threshold): freeing Aumentum's and dead connections; editors' are kept."
  Free-Gsrvr ($docsvr + $dead) 'leaked'
  RestartService
} else {
  $old = @($dead | Where-Object { $_.Start -lt $cut })
  if ($old.Count) { Log "Freeing $($old.Count) dead connection(s) older than $DeadMinutes min."; Free-Gsrvr $old 'client gone' }
}

Get-ChildItem $LogDir -Filter 'arcsde-watchdog-*.log' | Where-Object { $_.LastWriteTime -lt (Get-Date).AddDays(-90) } | Remove-Item -Force
exit 0
