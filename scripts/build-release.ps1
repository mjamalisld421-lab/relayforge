[CmdletBinding()]
param([string]$OutputDirectory = (Join-Path $PSScriptRoot "..\outputs\release"))

$ErrorActionPreference = "Stop"
$repo=(Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $repo
try {
    cargo build --release --locked -p relayforge-api -p relayforge-worker
    if($LASTEXITCODE -ne 0){throw "Release build failed."}
    New-Item -ItemType Directory -Force -Path $OutputDirectory|Out-Null
    $suffix=if($IsWindows){".exe"}else{""}
    Copy-Item -LiteralPath (Join-Path $repo "target\release\relayforge-api$suffix") -Destination $OutputDirectory -Force
    Copy-Item -LiteralPath (Join-Path $repo "target\release\relayforge-worker$suffix") -Destination $OutputDirectory -Force
    Get-FileHash (Join-Path $OutputDirectory "relayforge-api$suffix"),(Join-Path $OutputDirectory "relayforge-worker$suffix") -Algorithm SHA256
} finally { Pop-Location }
