# connect.ps1 — SSH rapide vers l'instance Frankfurt HFT
# Usage: .\connect.ps1

$ErrorActionPreference = "Stop"
$ROOT = Split-Path -Parent $PSScriptRoot
$KEY = Join-Path $ROOT "keys\frankfurt-rt-key.pem"
$USER = "ubuntu"
$HOST_IP = "18.199.22.32"

if (-not (Test-Path $KEY)) {
    Write-Error "Clé SSH introuvable: $KEY"
    exit 1
}

Write-Host "=== Connexion Frankfurt HFT ===" -ForegroundColor Cyan
Write-Host "Instance : i-0ecf43c3ededd255e"
Write-Host "IP       : $HOST_IP (Elastic IP stable)"
Write-Host "User     : $USER"
Write-Host "Key      : $KEY"
Write-Host ""

ssh -o StrictHostKeyChecking=no -i $KEY "$USER@$HOST_IP" $args
