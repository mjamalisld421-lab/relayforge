[CmdletBinding()]
param(
    [string]$BaseUrl = "http://127.0.0.1:3000"
)

$ErrorActionPreference = "Stop"
$client = [System.Net.Http.HttpClient]::new()

try {
    $healthResponse = $client.GetAsync("$BaseUrl/health/live").GetAwaiter().GetResult()
    if ($healthResponse.StatusCode -ne [System.Net.HttpStatusCode]::OK) {
        throw "Health endpoint returned HTTP $([int]$healthResponse.StatusCode)."
    }

    $contentType = $healthResponse.Content.Headers.ContentType.MediaType
    if ($contentType -ne "application/json") {
        throw "Health endpoint returned unexpected Content-Type '$contentType'."
    }

    $healthBody = $healthResponse.Content.ReadAsStringAsync().GetAwaiter().GetResult() | ConvertFrom-Json
    if ($healthBody.service -ne "relayforge-api" -or $healthBody.status -ne "ok") {
        throw "Health endpoint returned unexpected JSON."
    }

    $missingResponse = $client.GetAsync("$BaseUrl/does-not-exist").GetAwaiter().GetResult()
    if ($missingResponse.StatusCode -ne [System.Net.HttpStatusCode]::NotFound) {
        throw "Unknown route returned HTTP $([int]$missingResponse.StatusCode), expected 404."
    }

    Write-Host "RelayForge API smoke test passed." -ForegroundColor Green
    exit 0
}
catch {
    Write-Error "RelayForge API smoke test failed: $($_.Exception.Message)"
    exit 1
}
finally {
    $client.Dispose()
}

