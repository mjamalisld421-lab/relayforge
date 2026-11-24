[CmdletBinding()]
param(
    [string]$PostgresBin = "C:\Program Files\PostgreSQL\17\bin",
    [string]$DataDirectory = (Join-Path $PSScriptRoot "..\work\postgres17-data"),
    [int]$Port = 55432
)

$ErrorActionPreference = "Stop"
$repositoryRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$initDb = Join-Path $PostgresBin "initdb.exe"
$psql = Join-Path $PostgresBin "psql.exe"
$createdb = Join-Path $PostgresBin "createdb.exe"
$pgCtl = Join-Path $PostgresBin "pg_ctl.exe"

foreach ($command in @($initDb, $psql, $createdb, $pgCtl)) {
    if (-not (Test-Path -LiteralPath $command)) {
        throw "Required PostgreSQL command was not found: $command"
    }
}
if (Test-Path -LiteralPath (Join-Path $DataDirectory "PG_VERSION")) {
    Write-Host "RelayForge PostgreSQL is already initialized. Starting it instead."
    & (Join-Path $PSScriptRoot "start-postgres.ps1") -PostgresBin $PostgresBin -DataDirectory $DataDirectory -Port $Port
    exit $LASTEXITCODE
}

New-Item -ItemType Directory -Path (Split-Path $DataDirectory -Parent) -Force | Out-Null
& $initDb -D $DataDirectory --username=postgres --encoding=UTF8 --locale=C --auth-local=trust --auth-host=trust
if ($LASTEXITCODE -ne 0) {
    throw "PostgreSQL cluster initialization failed."
}

& (Join-Path $PSScriptRoot "start-postgres.ps1") -PostgresBin $PostgresBin -DataDirectory $DataDirectory -Port $Port
$password = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(32)).ToLowerInvariant()
$createRoleSql = "CREATE ROLE relayforge_app LOGIN PASSWORD '$password';"
& $psql -h 127.0.0.1 -p $Port -U postgres -d postgres -v ON_ERROR_STOP=1 -c $createRoleSql | Out-Null
if ($LASTEXITCODE -ne 0) { throw "RelayForge database role creation failed." }
& $createdb -h 127.0.0.1 -p $Port -U postgres -O relayforge_app relayforge_dev
if ($LASTEXITCODE -ne 0) { throw "Development database creation failed." }
& $createdb -h 127.0.0.1 -p $Port -U postgres -O relayforge_app relayforge_test
if ($LASTEXITCODE -ne 0) { throw "Test database creation failed." }

$hbaPath = Join-Path $DataDirectory "pg_hba.conf"
$hba = (Get-Content -LiteralPath $hbaPath -Raw).Replace(
    "127.0.0.1/32            trust",
    "127.0.0.1/32            scram-sha-256"
).Replace(
    "::1/128                 trust",
    "::1/128                 scram-sha-256"
)
[IO.File]::WriteAllText($hbaPath, $hba, [Text.UTF8Encoding]::new($false))
& $pgCtl reload -D $DataDirectory
if ($LASTEXITCODE -ne 0) { throw "PostgreSQL authentication reload failed." }

$envPath = Join-Path $repositoryRoot ".env"
if (-not (Test-Path -LiteralPath $envPath)) {
    Copy-Item -LiteralPath (Join-Path $repositoryRoot ".env.example") -Destination $envPath
}
$lines = [Collections.Generic.List[string]](Get-Content -LiteralPath $envPath)
$settings = [ordered]@{
    POSTGRES_PASSWORD = $password
    POSTGRES_PORT = $Port
    DATABASE_URL = "postgres://relayforge_app:$password@127.0.0.1:$Port/relayforge_dev"
    TEST_DATABASE_URL = "postgres://relayforge_app:$password@127.0.0.1:$Port/relayforge_test"
}
foreach ($setting in $settings.GetEnumerator()) {
    $found = $false
    for ($index = 0; $index -lt $lines.Count; $index++) {
        if ($lines[$index] -like "$($setting.Key)=*") {
            $lines[$index] = "$($setting.Key)=$($setting.Value)"
            $found = $true
            break
        }
    }
    if (-not $found) { $lines.Add("$($setting.Key)=$($setting.Value)") }
}
[IO.File]::WriteAllLines($envPath, $lines, [Text.UTF8Encoding]::new($false))

Write-Host "RelayForge PostgreSQL initialized with SCRAM authentication." -ForegroundColor Green
Write-Host "Created relayforge_dev and relayforge_test; credentials were written only to ignored .env."

