# start.ps1 — Démarre l'instance et attend qu'elle soit healthy
# Usage: .\start.ps1

$ErrorActionPreference = "Stop"
$REGION = "eu-central-1"
$INSTANCE_ID = "i-0ecf43c3ededd255e"
$EIP_ALLOC = "eipalloc-0e9579e668a7b94e4"

Write-Host "=== START INSTANCE Frankfurt HFT ===" -ForegroundColor Cyan

Write-Host "1. Start..."
aws ec2 start-instances --instance-ids $INSTANCE_ID --region $REGION --query "StartingInstances[0].{ID:InstanceId,State:CurrentState.Name}" --output table

Write-Host "2. Attente running..."
aws ec2 wait instance-running --instance-ids $INSTANCE_ID --region $REGION

Write-Host "3. Vérification Elastic IP..."
$currentIP = aws ec2 describe-instances --instance-ids $INSTANCE_ID --region $REGION --query "Reservations[0].Instances[0].PublicIpAddress" --output text
if ($currentIP -ne "18.199.22.32") {
    Write-Host "   ⚠ IP différente ($currentIP), réassociation EIP..." -ForegroundColor Yellow
    aws ec2 associate-address --instance-id $INSTANCE_ID --allocation-id $EIP_ALLOC --region $REGION
}

Write-Host "4. Attente status-ok (SSH ready)..."
aws ec2 wait instance-status-ok --instance-ids $INSTANCE_ID --region $REGION

Write-Host ""
Write-Host "✅ Instance démarrée et healthy. Services auto-start :" -ForegroundColor Green
Write-Host "   - mn-engine.service (SCHED_FIFO 99)"
Write-Host "   - pin-irqs.service (IRQ -> CPU 0)"
Write-Host "   - cpu-performance.service (governor)"
Write-Host "   - chrony (PTP /dev/ptp0)"
Write-Host ""
Write-Host "SSH : .\connect.ps1"
Write-Host "Status complet : .\status.ps1"
