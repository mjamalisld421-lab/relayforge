[CmdletBinding()]
param(
    [string]$PostgresBin = "C:\Program Files\PostgreSQL\17\bin",
    [string]$DataDirectory = (Join-Path $PSScriptRoot "..\work\postgres17-data")
)

$ErrorActionPreference = "Stop"
$pgCtl = Join-Path $PostgresBin "pg_ctl.exe"
if (-not (Test-Path -LiteralPath $pgCtl)) {
    throw "PostgreSQL pg_ctl.exe was not found at '$PostgresBin'."
}

& $pgCtl status -D $DataDirectory *> $null
if ($LASTEXITCODE -ne 0) {
    Write-Host "RelayForge PostgreSQL is not running."
    exit 0
}

& $pgCtl -D $DataDirectory -m fast -w stop
if ($LASTEXITCODE -ne 0) {
    throw "PostgreSQL failed to stop cleanly."
}
Write-Host "RelayForge PostgreSQL stopped cleanly." -ForegroundColor Green

