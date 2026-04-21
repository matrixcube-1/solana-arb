Get-ChildItem C:\Workspace\solana-arb\*.md | ForEach-Object {
  $head = (Get-Content $_.FullName -TotalCount 6 -ErrorAction SilentlyContinue) -join ' // '
  if ($head.Length -gt 220) { $head = $head.Substring(0, 220) + '...' }
  [PSCustomObject]@{
    Name     = $_.Name
    SizeKB   = [math]::Round($_.Length/1KB, 1)
    Modified = $_.LastWriteTime.ToString('yyyy-MM-dd')
    Head     = $head
  }
} | Sort-Object Modified | Format-Table -AutoSize -Wrap
