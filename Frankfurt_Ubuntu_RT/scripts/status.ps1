# status.ps1 — Status complet de l'instance Frankfurt HFT
# Usage: .\status.ps1

$ErrorActionPreference = "Continue"
$REGION = "eu-central-1"
$INSTANCE_ID = "i-0ecf43c3ededd255e"
$IP = "18.199.22.32"

Write-Host "=== AWS STATUS ===" -ForegroundColor Cyan
aws ec2 describe-instances --instance-ids $INSTANCE_ID --region $REGION `
    --query "Reservations[0].Instances[0].{State:State.Name,Type:InstanceType,IP:PublicIpAddress,AZ:Placement.AvailabilityZone,PG:Placement.GroupName,Launch:LaunchTime}" `
    --output table

Write-Host ""
Write-Host "=== PROTECTIONS ===" -ForegroundColor Cyan
$stop = aws ec2 describe-instance-attribute --instance-id $INSTANCE_ID --region $REGION --attribute disableApiStop --query "DisableApiStop.Value" --output text
$term = aws ec2 describe-instance-attribute --instance-id $INSTANCE_ID --region $REGION --attribute disableApiTermination --query "DisableApiTermination.Value" --output text
Write-Host "Stop Protection        : $stop"
Write-Host "Termination Protection : $term"

Write-Host ""
Write-Host "=== LIVE HEALTH ===" -ForegroundColor Cyan
$KEY = Join-Path (Split-Path -Parent $PSScriptRoot) "keys\frankfurt-rt-key.pem"
$remoteCmd = 'echo Kernel       : $(uname -r); ' +
             'echo Uptime       : $(uptime -p); ' +
             'echo CPU_isolated : $(cat /sys/devices/system/cpu/isolated); ' +
             'echo HugePages    : $(grep HugePages_Total /proc/meminfo | awk ''{print $2}'') x 1GB; ' +
             'echo mn-engine    : $(systemctl is-active mn-engine); ' +
             'echo chrony_PTP   : $(chronyc tracking 2>/dev/null | grep -E ''System time|Leap'' | head -1); ' +
             'printf "Jito ping    : "; ping -c 5 -i 0.2 -q frankfurt.mainnet.block-engine.jito.wtf 2>/dev/null | tail -1'
ssh -o StrictHostKeyChecking=no -o ConnectTimeout=10 -i $KEY "ubuntu@$IP" $remoteCmd
