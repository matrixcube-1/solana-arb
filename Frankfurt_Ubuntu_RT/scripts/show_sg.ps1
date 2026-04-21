$json = Get-Content C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT\sg_dump.json -Raw | ConvertFrom-Json
$perms = $json.SecurityGroups[0].IpPermissions
foreach ($p in $perms) {
  $from  = $p.FromPort
  $to    = $p.ToPort
  $proto = $p.IpProtocol
  $cidrs = ($p.IpRanges | ForEach-Object { $_.CidrIp }) -join ','
  Write-Host ("proto={0,-4} from={1,-5} to={2,-5} sources={3}" -f $proto,$from,$to,$cidrs)
}
