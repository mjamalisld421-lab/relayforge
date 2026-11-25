[CmdletBinding()]
param(
    [string]$BaseUrl = "http://127.0.0.1:3000",
    [string]$DataDirectory = (Join-Path $PSScriptRoot "..\work\postgres17-data")
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$resolvedData = (Resolve-Path -LiteralPath $DataDirectory).Path
$expectedRoot = Join-Path $repo "work"
if (-not $resolvedData.StartsWith($expectedRoot, [StringComparison]::OrdinalIgnoreCase)) {
    throw "Refusing to interrupt PostgreSQL outside RelayForge's ignored work directory: $resolvedData"
}

$before = Invoke-WebRequest -UseBasicParsing "$BaseUrl/health/ready"
if ($before.StatusCode -ne 200) { throw "API readiness was not healthy before the test." }

try {
    & (Join-Path $PSScriptRoot "stop-postgres.ps1") -DataDirectory $resolvedData
    $failedReady = $false
    for ($i=0; $i -lt 20; $i++) {
        $response = Invoke-WebRequest -UseBasicParsing "$BaseUrl/health/ready" -SkipHttpErrorCheck -TimeoutSec 10
        if ($response.StatusCode -eq 503) { $failedReady = $true; break }
        Start-Sleep -Milliseconds 250
    }
    if (-not $failedReady) { throw "Readiness did not report 503 while the dedicated database was stopped." }
} finally {
    & (Join-Path $PSScriptRoot "start-postgres.ps1") -DataDirectory $resolvedData
}

$restored = $false
for ($i=0; $i -lt 40; $i++) {
    try { if ((Invoke-WebRequest -UseBasicParsing "$BaseUrl/health/ready" -TimeoutSec 2).StatusCode -eq 200) { $restored=$true; break } } catch {}
    Start-Sleep -Milliseconds 250
}
if (-not $restored) { throw "Readiness did not recover after the dedicated database restarted." }
Write-Host "DATABASE_FAULT_TEST_PASS readiness_healthy_before=true outage_status=503 readiness_recovered=true" -ForegroundColor Green
