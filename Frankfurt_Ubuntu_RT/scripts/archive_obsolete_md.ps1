# Archive 23 obsolete .md files from workspace root + Frankfurt_Ubuntu_RT/
# into docs/archive/2026-04-20/
# This is reversible: Move-Item preserves content. To finally delete, remove the archive folder.

$ErrorActionPreference = 'Stop'
$dest = 'C:\Workspace\solana-arb\docs\archive\2026-04-20'

$toArchiveRoot = @(
  # 13-14 avril — pre-restructuration
  'ARCHITECTURE_MODULES.md',
  'ARCHITECTURE_UML.md',
  'PROCESS_ASSEMBLAGE.md',
  'STRATEGIC_INTEL.md',
  'AUDIT_PART1.md',
  'AUDIT_PART2.md',
  'AUDIT_PART3.md',
  'AUDIT_REAL_WORLD.md',
  'ROADMAP_FIXES.md',

  # 19 avril — pre-Frankfurt session (364 tests baseline)
  'ETAT_COMPLET.md',
  'NO_DEGRADATION_REPORT.md',
  'TASK_BOARD.md',
  'FRANKFURT_DEPLOY_GUIDE.md',
  'PROGRESS_SUMMARY.md',
  'AUDIT_FINAL_100_POINTS.md',
  'AUDIT_EXECUTION_19AVRIL.md',

  # 20 avril — build sprint reports, facts absorbed in ROADMAP/STATUS
  'PRE_BUILD_VERIFICATION_REPORT.md',
  'CODE_ANALYSIS_COMPLETE_20AVRIL.md',
  'PLAN_TRAVAIL_DEMAIN.md',
  'SESSION_HANDOFF.md',
  'CORRECTION_REPORT_20AVRIL.md',
  'BUILD_STATUS_20AVRIL.md',
  'BUILD_PROGRESS_16H20.md'
)

$toArchiveFrankfurt = @(
  'ACCESS_VERIFICATION_20AVRIL.md'
)

$moved = 0; $missed = 0
foreach ($f in $toArchiveRoot) {
  $src = Join-Path 'C:\Workspace\solana-arb' $f
  if (Test-Path $src) {
    Move-Item -Path $src -Destination $dest -Force
    Write-Host "MOVED: $f"
    $moved++
  } else {
    Write-Host "SKIP (not found): $f"
    $missed++
  }
}

foreach ($f in $toArchiveFrankfurt) {
  $src = Join-Path 'C:\Workspace\solana-arb\Frankfurt_Ubuntu_RT' $f
  if (Test-Path $src) {
    Move-Item -Path $src -Destination $dest -Force
    Write-Host "MOVED (Frankfurt_Ubuntu_RT): $f"
    $moved++
  } else {
    Write-Host "SKIP (not found): $f"
    $missed++
  }
}

Write-Host ""
Write-Host ("Total moved: {0}   Missed: {1}" -f $moved, $missed)
Write-Host ""
Write-Host "=== Archived files ==="
Get-ChildItem $dest | Sort-Object Name | ForEach-Object { Write-Host ("  {0,-50} {1,8:N1} KB" -f $_.Name, ($_.Length/1KB)) }
