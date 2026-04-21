# stop.ps1 — Arrêt propre de l'instance (désactive temporairement stop-protection)
# Usage: .\stop.ps1

$ErrorActionPreference = "Stop"
$REGION = "eu-central-1"
$INSTANCE_ID = "i-0ecf43c3ededd255e"

Write-Host "=== STOP INSTANCE Frankfurt HFT ===" -ForegroundColor Yellow
Write-Host "Instance : $INSTANCE_ID"
Write-Host ""
$confirm = Read-Host "Confirmer l'arret ? (tapez OUI)"
if ($confirm -ne "OUI") {
    Write-Host "Annulé." -ForegroundColor Red
    exit 0
}

Write-Host "1. Désactivation temporaire de Stop Protection..."
aws ec2 modify-instance-attribute --instance-id $INSTANCE_ID --region $REGION --no-disable-api-stop

Write-Host "2. Arrêt de l'instance..."
aws ec2 stop-instances --instance-ids $INSTANCE_ID --region $REGION --query "StoppingInstances[0].{ID:InstanceId,State:CurrentState.Name}" --output table

Write-Host "3. Attente stopped..."
aws ec2 wait instance-stopped --instance-ids $INSTANCE_ID --region $REGION

Write-Host "4. Réactivation Stop Protection..."
aws ec2 modify-instance-attribute --instance-id $INSTANCE_ID --region $REGION --disable-api-stop

Write-Host ""
Write-Host "✅ Instance stoppée. Elastic IP 18.199.22.32 reste allouée (pas de frais pendant stop)." -ForegroundColor Green
Write-Host "Pour redémarrer : .\start.ps1"
