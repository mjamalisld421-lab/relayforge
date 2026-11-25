[CmdletBinding()]
param([string]$BaseUrl = "http://127.0.0.1:3000")

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$envFile = Join-Path $repo ".env"
$workerBinary = Join-Path $repo "target\debug\relayforge-worker.exe"
if (-not (Test-Path -LiteralPath $workerBinary)) { throw "Build relayforge-worker before running this test." }

function Read-DotEnv([string]$Name) {
    $line = Get-Content -LiteralPath $envFile | Where-Object { $_ -match "^$([regex]::Escape($Name))=" } | Select-Object -Last 1
    if (-not $line) { return $null }
    return ($line -split "=", 2)[1]
}
$email=Read-DotEnv "BOOTSTRAP_ADMIN_EMAIL"; $password=Read-DotEnv "BOOTSTRAP_ADMIN_PASSWORD"
if (-not $email -or -not $password) { throw "Ignored .env must contain the local bootstrap credentials." }
$session=New-Object Microsoft.PowerShell.Commands.WebRequestSession
$login=Invoke-RestMethod -Method Post -Uri "$BaseUrl/api/v1/auth/login" -WebSession $session -ContentType "application/json" -Body (@{email=$email;password=$password}|ConvertTo-Json)
$workspace=$login.workspaces[0].id
$headers=@{"X-CSRF-Token"=$login.csrf_token;"X-Workspace-Id"=$workspace;"Idempotency-Key"="crash-$([guid]::NewGuid().ToString('N'))"}
$body=@{job_type="test.sleep";queue_name="default";payload=@{milliseconds=10000};max_attempts=3}|ConvertTo-Json -Depth 4

$work=Join-Path $repo "work\worker-crash-test"; New-Item -ItemType Directory -Force $work|Out-Null
$workerA=$null; $workerB=$null
try {
    $workerA=Start-Process -FilePath $workerBinary -WorkingDirectory $repo -RedirectStandardOutput (Join-Path $work "worker-a.out.log") -RedirectStandardError (Join-Path $work "worker-a.err.log") -WindowStyle Hidden -PassThru
    $job=Invoke-RestMethod -Method Post -Uri "$BaseUrl/api/v1/jobs" -WebSession $session -Headers $headers -ContentType "application/json" -Body $body
    for($i=0;$i -lt 80;$i++){ $current=Invoke-RestMethod -Uri "$BaseUrl/api/v1/jobs/$($job.id)" -WebSession $session -Headers $headers; if($current.status -eq "RUNNING"){break}; Start-Sleep -Milliseconds 250 }
    if($current.status -ne "RUNNING"){throw "Worker A did not claim the test job."}
    Stop-Process -Id $workerA.Id -Force
    $workerB=Start-Process -FilePath $workerBinary -WorkingDirectory $repo -RedirectStandardOutput (Join-Path $work "worker-b.out.log") -RedirectStandardError (Join-Path $work "worker-b.err.log") -WindowStyle Hidden -PassThru
    for($i=0;$i -lt 240;$i++){ $current=Invoke-RestMethod -Uri "$BaseUrl/api/v1/jobs/$($job.id)" -WebSession $session -Headers $headers; if($current.status -in @("SUCCEEDED","DEAD_LETTER")){break}; Start-Sleep -Milliseconds 500 }
    if($current.status -ne "SUCCEEDED"){throw "Recovered job ended as $($current.status), expected SUCCEEDED."}
    $attempts=Invoke-RestMethod -Uri "$BaseUrl/api/v1/jobs/$($job.id)/attempts" -WebSession $session -Headers $headers
    if($attempts.Count -ne 2 -or $attempts[0].status -ne "LEASE_EXPIRED" -or $attempts[1].status -ne "SUCCEEDED"){throw "Attempt history did not prove lease recovery."}
    Write-Host "WORKER_CRASH_TEST_PASS job_id=$($job.id) attempts=2 first=LEASE_EXPIRED second=SUCCEEDED" -ForegroundColor Green
} finally {
    if($workerA -and -not $workerA.HasExited){Stop-Process -Id $workerA.Id -Force -ErrorAction SilentlyContinue}
    if($workerB -and -not $workerB.HasExited){Stop-Process -Id $workerB.Id -Force -ErrorAction SilentlyContinue}
}
