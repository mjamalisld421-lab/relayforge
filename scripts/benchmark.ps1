[CmdletBinding()]
param(
    [ValidateRange(1, 10000)][int]$Jobs = 100,
    [string]$BaseUrl = "http://127.0.0.1:3000",
    [string]$OutputPath = "",
    [string]$PostgresBin = "C:\Program Files\PostgreSQL\17\bin"
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$envFile = Join-Path $repo ".env"
if (-not (Test-Path -LiteralPath $envFile)) { throw "Missing .env. Run scripts/setup-postgres.ps1 first." }

function Read-DotEnv([string]$Name) {
    $line = Get-Content -LiteralPath $envFile | Where-Object { $_ -match "^$([regex]::Escape($Name))=" } | Select-Object -Last 1
    if (-not $line) { return $null }
    return ($line -split "=", 2)[1]
}

$email = Read-DotEnv "BOOTSTRAP_ADMIN_EMAIL"
$password = Read-DotEnv "BOOTSTRAP_ADMIN_PASSWORD"
$databaseUrl = Read-DotEnv "DATABASE_URL"
if (-not $email -or -not $password) { throw "Benchmark login requires BOOTSTRAP_ADMIN_EMAIL and BOOTSTRAP_ADMIN_PASSWORD in ignored .env." }
if (-not $databaseUrl) { throw "DATABASE_URL is missing from .env." }

$session = New-Object Microsoft.PowerShell.Commands.WebRequestSession
$login = Invoke-RestMethod -Method Post -Uri "$BaseUrl/api/v1/auth/login" -WebSession $session -ContentType "application/json" -Body (@{ email=$email; password=$password } | ConvertTo-Json)
$workspaceId = $login.workspaces[0].id
if (-not $workspaceId) { throw "Benchmark user has no workspace." }
$headers = @{ "X-CSRF-Token"=$login.csrf_token; "X-Workspace-Id"=$workspaceId }
$runId = "bench-$([guid]::NewGuid().ToString('N'))"
$submissionMs = [System.Collections.Generic.List[double]]::new()
$started = Get-Date

for ($i = 0; $i -lt $Jobs; $i++) {
    $body = @{ job_type="report.generate"; queue_name="reports"; payload=@{ values=@(1,2,3,4,5); benchmark_run=$runId; sequence=$i }; max_attempts=3 } | ConvertTo-Json -Depth 5
    $timer = [System.Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        try {
            Invoke-RestMethod -Method Post -Uri "$BaseUrl/api/v1/jobs" -WebSession $session -Headers ($headers + @{ "Idempotency-Key"="$runId-$i" }) -ContentType "application/json" -Body $body | Out-Null
            break
        } catch {
            if ($_.Exception.Response.StatusCode.value__ -ne 429) { throw }
            Start-Sleep -Seconds 1
        }
    }
    $timer.Stop()
    $submissionMs.Add($timer.Elapsed.TotalMilliseconds)
}
$submittedAt = Get-Date

$psql = Join-Path $PostgresBin "psql.exe"
if (-not (Test-Path -LiteralPath $psql)) { throw "psql was not found at $psql" }
$terminal = 0
while ($terminal -lt $Jobs) {
    $value = & $psql $databaseUrl -X -q -t -A -c "SELECT count(*) FROM jobs WHERE workspace_id='$workspaceId' AND payload->>'benchmark_run'='$runId' AND status IN ('SUCCEEDED','DEAD_LETTER','CANCELLED');"
    if ($LASTEXITCODE -ne 0) { throw "Benchmark status query failed." }
    $terminal = [int]($value.Trim())
    if ($terminal -lt $Jobs) { Start-Sleep -Milliseconds 250 }
}
$completedAt = Get-Date
$latencyCsv = & $psql $databaseUrl -X -q -t -A -F ',' -c "SELECT round(percentile_cont(0.50) WITHIN GROUP (ORDER BY extract(epoch FROM (updated_at-created_at))*1000)::numeric,2),round(percentile_cont(0.95) WITHIN GROUP (ORDER BY extract(epoch FROM (updated_at-created_at))*1000)::numeric,2),round(percentile_cont(0.99) WITHIN GROUP (ORDER BY extract(epoch FROM (updated_at-created_at))*1000)::numeric,2),count(*) FILTER (WHERE status='SUCCEEDED'),count(*) FILTER (WHERE status='DEAD_LETTER') FROM jobs WHERE workspace_id='$workspaceId' AND payload->>'benchmark_run'='$runId';"
if ($LASTEXITCODE -ne 0) { throw "Benchmark percentile query failed." }
$parts = $latencyCsv.Trim() -split ','
$sorted = $submissionMs | Sort-Object
function Percentile([double[]]$Values, [double]$P) { return $Values[[math]::Min($Values.Count-1, [math]::Floor($Values.Count*$P))] }
$submissionSeconds = ($submittedAt-$started).TotalSeconds
$totalSeconds = ($completedAt-$started).TotalSeconds
$result = [ordered]@{
    run_id=$runId; jobs=$Jobs; started_at=$started.ToUniversalTime().ToString("o")
    submission_seconds=[math]::Round($submissionSeconds,3); submission_jobs_per_second=[math]::Round($Jobs/$submissionSeconds,2)
    completion_seconds=[math]::Round($totalSeconds,3); completed_jobs_per_second=[math]::Round($Jobs/$totalSeconds,2)
    submission_p50_ms=[math]::Round((Percentile $sorted 0.50),2); submission_p95_ms=[math]::Round((Percentile $sorted 0.95),2); submission_p99_ms=[math]::Round((Percentile $sorted 0.99),2)
    end_to_end_p50_ms=[double]$parts[0]; end_to_end_p95_ms=[double]$parts[1]; end_to_end_p99_ms=[double]$parts[2]
    succeeded=[int]$parts[3]; dead_letter=[int]$parts[4]
}
if (-not $OutputPath) { $OutputPath = Join-Path $repo "outputs\benchmark-$runId.json" }
$directory = Split-Path $OutputPath -Parent
if ($directory) { New-Item -ItemType Directory -Force -Path $directory | Out-Null }
$result | ConvertTo-Json | Set-Content -LiteralPath $OutputPath -Encoding utf8
$result | Format-List
Write-Host "Benchmark evidence written to $OutputPath" -ForegroundColor Green
