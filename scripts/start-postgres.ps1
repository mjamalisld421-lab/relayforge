[CmdletBinding()]
param(
    [string]$PostgresBin = "C:\Program Files\PostgreSQL\17\bin",
    [string]$DataDirectory = (Join-Path $PSScriptRoot "..\work\postgres17-data"),
    [int]$Port = 55432
)

$ErrorActionPreference = "Stop"
$pgCtl = Join-Path $PostgresBin "pg_ctl.exe"
if (-not (Test-Path -LiteralPath $pgCtl)) {
    throw "PostgreSQL 17 was not found at '$PostgresBin'. Install PostgreSQL or pass -PostgresBin."
}
if (-not (Test-Path -LiteralPath (Join-Path $DataDirectory "PG_VERSION"))) {
    throw "RelayForge PostgreSQL is not initialized. Run .\scripts\setup-postgres.ps1 first."
}

& $pgCtl status -D $DataDirectory *> $null
if ($LASTEXITCODE -eq 0) {
    Write-Host "RelayForge PostgreSQL is already running." -ForegroundColor Green
    exit 0
}

$logPath = Join-Path (Split-Path $DataDirectory -Parent) "postgres17.log"
& $pgCtl -D $DataDirectory -l $logPath -o "-p $Port -h 127.0.0.1" -w start
if ($LASTEXITCODE -ne 0) {
    throw "PostgreSQL failed to start. Review '$logPath'."
}
Write-Host "RelayForge PostgreSQL started on 127.0.0.1:$Port." -ForegroundColor Green

