# build_check.ps1 — Validation compilation Phase 2
# Usage: .\build_check.ps1

$ErrorActionPreference = "Stop"
$ROOT = "C:\Workspace\solana-arb"

Write-Host "=== BUILD CHECK Phase 2 ===" -ForegroundColor Cyan
Write-Host "Features: solana + grpc + quic" -ForegroundColor Yellow
Write-Host ""

# 1. Check formatting
Write-Host "1. cargo fmt --check..." -ForegroundColor Gray
$cargoFmt = cargo fmt --check 2>&1
if ($LASTEXITCODE -eq 0) {
    Write-Host "   ✓ Format OK" -ForegroundColor Green
} else {
    Write-Host "   ⚠ Format issues (run: cargo fmt)" -ForegroundColor Yellow
}

# 2. Check clippy
Write-Host "2. cargo clippy..." -ForegroundColor Gray
cargo clippy --workspace --features solana,grpc,quic -- -D warnings 2>&1 | Select-Object -Last 20
if ($LASTEXITCODE -eq 0) {
    Write-Host "   ✓ Clippy OK" -ForegroundColor Green
} else {
    Write-Host "   ✗ Clippy errors" -ForegroundColor Red
}

# 3. Check compilation (no build)
Write-Host "3. cargo check --features..." -ForegroundColor Gray
cargo check --package arb-network --features solana,grpc,quic 2>&1 | Select-Object -Last 20
if ($LASTEXITCODE -eq 0) {
    Write-Host "   ✓ Check OK" -ForegroundColor Green
} else {
    Write-Host "   ✗ Check failed" -ForegroundColor Red
}

# 4. Test arb-network avec features
Write-Host "4. cargo test arb-network --features..." -ForegroundColor Gray
cargo test --package arb-network --features solana,grpc,quic 2>&1 | Select-Object -Last 10
if ($LASTEXITCODE -eq 0) {
    Write-Host "   ✓ Tests OK" -ForegroundColor Green
} else {
    Write-Host "   ✗ Tests failed" -ForegroundColor Red
}

Write-Host ""
Write-Host "=== BUILD CHECK Complete ===" -ForegroundColor Cyan
Write-Host "Next: Deploy to Frankfurt Ubuntu RT and build release binary"
