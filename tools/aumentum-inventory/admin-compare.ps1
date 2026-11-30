<#
  ADMIN PRIVILEGE COMPARISON - READ-ONLY. Run inside a Remote Desktop session (as an administrator) via
  RUN-ME-ADMIN-COMPARE.cmd, on each server whose rights matter (REGISTRY .5, .6, PRODUCTION .2).
  Compares two accounts side by side:
    1. Domain account flags (enabled, adminCount, password/expiry, logon restrictions)
    2. Every group each account is in, nested groups included (Domain Admins, Enterprise Admins, ...)
    3. Who is in THIS server's local Administrators / Remote Desktop Users groups
    4. Windows user rights on THIS server (secedit export to a temp file, deleted afterwards)
    5. SQL Server roles on the local default instance, if one runs here (sysadmin etc.)
  Nothing is changed. Writes <OutDir>\lrs-capture\admin-compare-<A>-<B>-<COMPUTER>.txt. PowerShell 3+.
#>
param([string]$A = 'Administrator', [string]$B = 'jdalyop',
      [string]$OutDir = (Split-Path -Parent $MyInvocation.MyCommand.Path))
$ErrorActionPreference = 'Continue'
foreach ($n in $A, $B) { if ($n -notmatch '^[A-Za-z0-9._ -]+$') { throw "Bad account name: $n" } }
$dir = Join-Path $OutDir 'lrs-capture'; New-Item -ItemType Directory -Path $dir -Force | Out-Null
$out = Join-Path $dir ("admin-compare-{0}-{1}-{2}.txt" -f ($A -replace ' ','_'), ($B -replace ' ','_'), $env:COMPUTERNAME)
function Log([string]$s, [string]$c = 'Gray') { Write-Host $s -ForegroundColor $c; $s | Out-File $out -Append -Encoding UTF8 }
"Admin comparison '$A' vs '$B', run $(Get-Date) on $env:COMPUTERNAME by $env:USERDOMAIN\$env:USERNAME" | Out-File $out -Encoding UTF8
function Row($label, $va, $vb) {
  $mark = if ("$va" -ne "$vb") { '  <-- DIFFERENT' } else { '' }
  Log ("{0,-42} {1,-28} {2,-28}{3}" -f $label, $va, $vb, $mark) $(if ($mark) { 'Yellow' } else { 'Gray' })
}

Add-Type -AssemblyName System.DirectoryServices.AccountManagement
$ctx = $null
try { $ctx = New-Object System.DirectoryServices.AccountManagement.PrincipalContext 'Domain' } catch { Log "No domain context: $_" 'Red' }
$info = @{}
foreach ($n in $A, $B) {
  $u = $null
  if ($ctx) { $u = [System.DirectoryServices.AccountManagement.UserPrincipal]::FindByIdentity($ctx, $n) }
  if (-not $u) {
    Log "Account '$n' not found in the domain. Accounts with a similar name (logon name | display name | admin groups):" 'Red'
    try {
      $last = ($n -split '[ ._-]')[-1]
      $ds = New-Object System.DirectoryServices.DirectorySearcher ("(&(objectCategory=person)(objectClass=user)(|(anr=$n)(anr=$last)))")
      foreach ($p in 'sAMAccountName','displayName','memberOf') { [void]$ds.PropertiesToLoad.Add($p) }
      foreach ($hit in $ds.FindAll()) {
        $adm = @($hit.Properties['memberof'] | Where-Object { $_ -match '^CN=(Domain Admins|Enterprise Admins|Schema Admins|Administrators),' } | ForEach-Object { ($_ -split ',')[0].Substring(3) }) -join ','
        Log ("   {0} | {1} | {2}" -f $hit.Properties['samaccountname'][0], $hit.Properties['displayname'][0], $adm)
      }
    } catch { Log "   search failed: $_" 'Red' }
    $info[$n] = $null; continue
  }
  $de = $u.GetUnderlyingObject()
  $groups = @(); $sids = @($u.Sid.Value)
  try { foreach ($g in $u.GetAuthorizationGroups()) { $groups += $g.Name; if ($g.Sid) { $sids += $g.Sid.Value } } }
  catch { Log "Nested groups of ${n} unreadable ($_); using direct groups" 'Red'; foreach ($g in $u.GetGroups()) { $groups += $g.Name; $sids += $g.Sid.Value } }
  $info[$n] = @{ U = $u; DE = $de; Groups = ($groups | Sort-Object -Unique); Sids = $sids }
}

Log "`n===== 1. Domain account =====" 'Cyan'
Row 'Property' $A $B
$ia = $info[$A]; $ib = $info[$B]
function P($i, $f) { if (-not $i) { return 'n/a' }; try { & $f $i } catch { '?' } }
Row 'SamAccountName / UPN' (P $ia { $args[0].U.UserPrincipalName }) (P $ib { $args[0].U.UserPrincipalName })
Row 'Enabled'              (P $ia { $args[0].U.Enabled }) (P $ib { $args[0].U.Enabled })
Row 'Built-in (RID 500)'   (P $ia { $args[0].U.Sid.Value.EndsWith('-500') }) (P $ib { $args[0].U.Sid.Value.EndsWith('-500') })
Row 'adminCount (protected admin)' (P $ia { "$($args[0].DE.adminCount)" }) (P $ib { "$($args[0].DE.adminCount)" })
Row 'Password never expires' (P $ia { $args[0].U.PasswordNeverExpires }) (P $ib { $args[0].U.PasswordNeverExpires })
Row 'Password last set'    (P $ia { $args[0].U.LastPasswordSet }) (P $ib { $args[0].U.LastPasswordSet })
Row 'Account expires'      (P $ia { $args[0].U.AccountExpirationDate }) (P $ib { $args[0].U.AccountExpirationDate })
Row 'Last logon (this DC)' (P $ia { $args[0].U.LastLogon }) (P $ib { $args[0].U.LastLogon })
Row 'Locked out'           (P $ia { $args[0].U.IsAccountLockedOut() }) (P $ib { $args[0].U.IsAccountLockedOut() })
Row 'Allowed workstations' (P $ia { "$($args[0].DE.userWorkstations)" }) (P $ib { "$($args[0].DE.userWorkstations)" })
Row 'Logon hours restricted' (P $ia { [bool]$args[0].DE.logonHours.Value }) (P $ib { [bool]$args[0].DE.logonHours.Value })
Row 'Sensitive, cannot be delegated' (P $ia { [bool]($args[0].DE.userAccountControl.Value -band 0x100000) }) (P $ib { [bool]($args[0].DE.userAccountControl.Value -band 0x100000) })

Log "`n===== 2. Groups (nested included) =====" 'Cyan'
$ga = if ($ia) { $ia.Groups } else { @() }; $gb = if ($ib) { $ib.Groups } else { @() }
$key = 'Domain Admins','Enterprise Admins','Schema Admins','Administrators','Account Operators','Server Operators','Backup Operators','Group Policy Creator Owners','DnsAdmins','Remote Desktop Users','Protected Users'
foreach ($g in $key) { Row $g ($ga -contains $g) ($gb -contains $g) }
Log "`nOnly $A is in:" 'Yellow'; $ga | Where-Object { $gb -notcontains $_ } | ForEach-Object { Log "   $_" }
Log "Only $B is in:" 'Yellow'; $gb | Where-Object { $ga -notcontains $_ } | ForEach-Object { Log "   $_" }
Log "Both are in:"; $ga | Where-Object { $gb -contains $_ } | ForEach-Object { Log "   $_" }

Log "`n===== 3. Local groups on $env:COMPUTERNAME =====" 'Cyan'
foreach ($lg in 'Administrators', 'Remote Desktop Users') { Log "--- $lg"; (net localgroup "$lg" 2>&1) | Select-Object -Skip 6 | Where-Object { $_ -and $_ -notmatch 'command completed' } | ForEach-Object { Log "   $_" } }

Log "`n===== 4. User rights on $env:COMPUTERNAME (marks who holds each right, directly or via a group) =====" 'Cyan'
$tmp = Join-Path $env:TEMP ("ur-{0}.inf" -f [guid]::NewGuid())
secedit /export /areas USER_RIGHTS /cfg $tmp /quiet | Out-Null
if (Test-Path $tmp) {
  Row 'Right' $A $B
  foreach ($line in Get-Content $tmp) {
    if ($line -notmatch '^(Se\w+)\s*=\s*(.*)$') { continue }
    $right = $Matches[1]
    $holders = $Matches[2].Split(',') | ForEach-Object { $_.Trim() } | ForEach-Object {
      if ($_ -like '*S-1-*') { $_.TrimStart('*') } else { try { (New-Object Security.Principal.NTAccount $_).Translate([Security.Principal.SecurityIdentifier]).Value } catch { $_ } } }
    $ha = if ($ia) { [bool]($ia.Sids | Where-Object { $holders -contains $_ }) } else { 'n/a' }
    $hb = if ($ib) { [bool]($ib.Sids | Where-Object { $holders -contains $_ }) } else { 'n/a' }
    Row $right $ha $hb
  }
  Remove-Item $tmp -Force
} else { Log 'secedit export failed (needs an elevated session)' 'Red' }
Log '(Local group SIDs like BUILTIN\Administrators are matched only if the account reaches them through a domain group seen above; section 3 shows direct local membership.)'

Log "`n===== 5. SQL Server roles on this server (default instance, Windows login of the person running this) =====" 'Cyan'
try {
  $con = New-Object System.Data.SqlClient.SqlConnection 'Data Source=.;Initial Catalog=master;Integrated Security=SSPI;Connect Timeout=5;Application Name=admin-compare (read-only)'
  $con.Open()
  $cmd = $con.CreateCommand()
  $cmd.CommandText = "SELECT p.name, p.type_desc, p.is_disabled, ISNULL(STUFF((SELECT ','+r.name FROM sys.server_role_members m JOIN sys.server_principals r ON r.principal_id=m.role_principal_id WHERE m.member_principal_id=p.principal_id FOR XML PATH('')),1,1,''),'') AS roles FROM sys.server_principals p WHERE p.type IN ('U','G') AND (p.name LIKE @a OR p.name LIKE @b OR p.name LIKE '%Admins%' OR p.name LIKE 'BUILTIN%') ORDER BY p.name"
  [void]$cmd.Parameters.AddWithValue('@a', "%\$A"); [void]$cmd.Parameters.AddWithValue('@b', "%\$B")
  $r = $cmd.ExecuteReader()
  while ($r.Read()) { Log ("   {0,-40} {1,-14} disabled={2}  roles={3}" -f $r[0], $r[1], $r[2], $r[3]) }
  $con.Close()
} catch { Log "   No local SQL Server reachable with this Windows login ($($_.Exception.Message.Split([char]10)[0]))" }

Log "`nDone. Output: $out" 'Green'
