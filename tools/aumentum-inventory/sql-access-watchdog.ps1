<#
  SQL ACCESS WATCHDOG - runs on the Registry server (10.10.10.5) as SYSTEM, from the scheduled tasks
  "SQL access watchdog" (daily 00:30) and "SQL access watchdog (startup)" (2 min after boot), both
  created by install-sql-access-watchdog.cmd.

  Why: the Windows firewall on .5 is OFF for the Domain profile and ON (block inbound) for Private
  and Public. While .5 is DomainAuthenticated SQL Server (TCP 1433) is reachable. When .5 loses
  contact with the domain controller (reboot before .2 answers, network drop; .2 was unwell and the
  second DC .8 is dead but still in DNS, Dec 2026) Windows puts the network in Public/Private and
  the firewall blocks 1433: the Registry, Aumentum and the Cadastre server cannot reach the database.

  Each run, in order:
    1. Network profile: if not DomainAuthenticated, logs which DC it can find (nltest) and restarts
       Network Location Awareness (NlaSvc) so Windows detects the domain again; rechecks.
    2. Firewall rule "PLAGIS SQL Server 1433": inbound TCP 1433 from -RemoteIp, ALL profiles, so SQL
       stays reachable even when step 1 cannot fix the profile. Created if missing; recreated if it
       is disabled or differs.
    3. SQL Server service(s) (MSSQLSERVER / MSSQL$*, not Windows' internal ##WID): start mode Automatic, and started if stopped.
    4. Port 1433 listening: logs a warning if not.
  Log: C:\Scripts\logs\sql-access-YYYYMMDD.log (kept 90 days). -DryRun: check and log, change nothing.
#>
param(
  [string]$RemoteIp = '10.10.10.0/24',
  [int]$Port = 1433,
  [switch]$DryRun,
  [string]$LogDir = 'C:\Scripts\logs',
  [string]$RuleName = 'PLAGIS SQL Server 1433'
)
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Path $LogDir -Force | Out-Null
$log = Join-Path $LogDir ("sql-access-{0}.log" -f (Get-Date -Format 'yyyyMMdd'))
function Log([string]$s) { $line = "{0}  {1}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $s; Write-Host $line; $line | Out-File $log -Append -Encoding UTF8 }
$dry = $(if ($DryRun) { '  [dry run]' } else { '' })

# --- 1. Network profile ------------------------------------------------------------------------
function Profiles { @(Get-NetConnectionProfile -ErrorAction SilentlyContinue) }
$bad = @(Profiles | Where-Object { $_.NetworkCategory -ne 'DomainAuthenticated' })
if ($bad.Count -eq 0) {
  Log ("network: {0}{1}" -f ((Profiles | ForEach-Object { "$($_.InterfaceAlias)=$($_.NetworkCategory)" }) -join ', '), $dry)
} else {
  Log ("network NOT on domain: {0}{1}" -f (($bad | ForEach-Object { "$($_.InterfaceAlias)=$($_.NetworkCategory) ($($_.Name))" }) -join ', '), $dry)
  $dc = (& nltest /dsgetdc:plagis.com 2>&1 | Out-String).Trim() -replace '\s*\r?\n\s*', ' | '
  Log "  nltest /dsgetdc:plagis.com -> $dc"
  if (-not $DryRun) {
    Log "  restarting Network Location Awareness (NlaSvc) ..."
    Restart-Service NlaSvc -Force -ErrorAction SilentlyContinue
    Start-Sleep 30
    Log ("  now: {0}" -f ((Profiles | ForEach-Object { "$($_.InterfaceAlias)=$($_.NetworkCategory)" }) -join ', '))
  }
}

# --- 2. Firewall rule for 1433 on all profiles -------------------------------------------------
$show = (& netsh advfirewall firewall show rule name="$RuleName" verbose 2>&1 | Out-String)
$ok = ($show -match 'Enabled:\s+Yes') -and ($show -match 'Profiles:\s+Domain,Private,Public') -and
      ($show -match "LocalPort:\s+$Port\b") -and ($show -match 'Action:\s+Allow') -and ($show -match 'Direction:\s+In')
if ($ok) {
  Log "firewall rule '$RuleName': OK (TCP $Port in, all profiles)"
} else {
  $why = $(if ($show -match 'No rules match') { 'missing' } else { 'disabled or different' })
  Log "firewall rule '$RuleName': $why; (re)creating: TCP $Port in from $RemoteIp, all profiles$dry"
  if (-not $DryRun) {
    & netsh advfirewall firewall delete rule name="$RuleName" 2>&1 | Out-Null
    # Every argument quoted: unquoted, PowerShell reads profile=domain,private,public as an array and
    # netsh got only profile=domain (10 Dec 2026).
    $r = (& netsh advfirewall firewall add rule "name=$RuleName" "dir=in" "action=allow" "protocol=TCP" "localport=$Port" "remoteip=$RemoteIp" "profile=any" "enable=yes" 2>&1 | Out-String).Trim()
    Log "  netsh: $r"
  }
}

# --- 3. SQL Server service(s) ------------------------------------------------------------------
# Skips Windows' own internal instances (MSSQL$MICROSOFT##WID etc.): Manual and started on demand by design.
$sql = @(Get-WmiObject Win32_Service | Where-Object { ($_.Name -eq 'MSSQLSERVER' -or $_.Name -like 'MSSQL$*') -and $_.Name -notlike '*##*' })
if ($sql.Count -eq 0) { Log "WARNING: no SQL Server service (MSSQLSERVER / MSSQL`$*) found" }
foreach ($s in $sql) {
  Log ("service {0}: {1}, start mode {2}" -f $s.Name, $s.State, $s.StartMode)
  if ($s.StartMode -ne 'Auto') {
    Log "  setting start mode to Automatic$dry"
    if (-not $DryRun) { & sc.exe config "$($s.Name)" start= auto 2>&1 | Out-Null }
  }
  if ($s.State -ne 'Running') {
    Log "  starting $($s.Name)$dry"
    if (-not $DryRun) {
      Start-Service -Name $s.Name -ErrorAction SilentlyContinue
      Start-Sleep 20
      Log ("  now {0}" -f (Get-Service -Name $s.Name).Status)
    }
  }
}

# --- 4. Port listening -------------------------------------------------------------------------
if (netstat -an -p TCP | Select-String -Pattern ":$Port\s+\S+\s+LISTENING" -Quiet) {
  Log "port ${Port}: listening"
} else {
  Log "WARNING: nothing is listening on TCP $Port (SQL Server on a different port, or not started)"
}

Get-ChildItem $LogDir -Filter 'sql-access-*.log' | Where-Object { $_.LastWriteTime -lt (Get-Date).AddDays(-90) } | Remove-Item -Force
exit 0
