<#
  REMOVE DC2 FROM DNS - run on the domain controller PLAGISPROJECT (10.10.10.2), admin prompt.
    List only:  powershell -NoProfile -ExecutionPolicy Bypass -File \\tsclient\inventory\remove-dc2-dns.ps1
    Delete:     powershell -NoProfile -ExecutionPolicy Bypass -File \\tsclient\inventory\remove-dc2-dns.ps1 -Apply

  Why: dc2.plagis.com (10.10.10.8) last replicated 2018-08-06 and is gone, but on 9 Dec 2026 DNS
  still advertised it as a domain controller (_ldap/_kerberos/_gc/_kpasswd SRV, gc._msdcs,
  NS, its GUID CNAME) and gave plagis.com itself three addresses: 10.10.10.2, 10.10.10.8 and
  192.168.56.1 (a VirtualBox host-only address dc2 registered). Clients pick one of the three for
  \\plagis.com\SYSVOL and sign-in, and wait on the two dead ones.

  Finds every DNS record, in every zone on this server, that points at dc2.plagis.com, 10.10.10.8
  or 192.168.56.1, or is dc2's own. Windows Server 2008 R2 has no DnsServer cmdlets, so it uses
  WMI (root\MicrosoftDNS). Saves the list to C:\Scripts\logs before deleting anything.
#>
param([switch]$Apply)
$ErrorActionPreference = 'Stop'
$dead = '(?i)(^|\s)(dc2\.plagis\.com\.?|10\.10\.10\.8|192\.168\.56\.1)$'
New-Item -ItemType Directory -Path 'C:\Scripts\logs' -Force | Out-Null
$out = 'C:\Scripts\logs\remove-dc2-dns-{0}.txt' -f (Get-Date -Format 'yyyyMMdd-HHmmss')

$all = Get-WmiObject -Namespace 'root\MicrosoftDNS' -Class 'MicrosoftDNS_ResourceRecord' |
  Where-Object { $_.ContainerName -notlike '..*' -and $_.ContainerName -ne 'TrustAnchors' }
$hits = @($all | Where-Object {
  ($_.RecordData -match $dead) -or ($_.OwnerName -match '(?i)^dc2\.plagis\.com$') -or
  ($_.TextRepresentation -match '(?i)\sdc2\.plagis\.com\.?$')
})

"Records pointing at dc2 / 10.10.10.8 / 192.168.56.1 on $env:COMPUTERNAME, $(Get-Date)" | Out-File $out -Encoding UTF8
foreach ($r in ($hits | Sort-Object ContainerName, OwnerName)) {
  $line = '{0,-22} {1}' -f $r.ContainerName, $r.TextRepresentation
  Write-Host $line
  $line | Out-File $out -Append -Encoding UTF8
}
Write-Host ''
Write-Host ("{0} record(s). List saved to {1}" -f $hits.Count, $out) -ForegroundColor Cyan
if ($hits.Count -eq 0) { exit 0 }
if (-not $Apply) {
  Write-Host 'Nothing deleted. Check the list: no record of PLAGISPROJECT / 10.10.10.2 may be in it. Then run again with -Apply.' -ForegroundColor Yellow
  exit 0
}

$failed = 0
foreach ($r in $hits) {
  try { $r.Delete(); Write-Host ('deleted  {0}' -f $r.TextRepresentation) -ForegroundColor Green }
  catch { $failed++; Write-Host ('FAILED   {0}: {1}' -f $r.TextRepresentation, $_.Exception.Message) -ForegroundColor Red }
}
& dnscmd /clearcache | Out-Null
Write-Host ''
Write-Host ("Deleted {0}, failed {1}. DNS server cache cleared." -f ($hits.Count - $failed), $failed) -ForegroundColor Cyan
Write-Host 'If dc2 records come back later, its computer object still exists: finish the AD Users and Computers step.'
