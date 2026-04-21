Get-ChildItem C:\Workspace\solana-arb\*.md |
  Sort-Object LastWriteTime |
  Select-Object Name,
    @{n='SizeKB';e={[math]::Round($_.Length/1KB, 1)}},
    @{n='Modified';e={$_.LastWriteTime.ToString('yyyy-MM-dd HH:mm')}} |
  Format-Table -AutoSize
