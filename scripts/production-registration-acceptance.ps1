param([string]$ApiUrl = "https://relayforge-production-981d81e3.up.railway.app")
$ErrorActionPreference = "Stop"

function Invoke-ExpectedFailure {
    param([scriptblock]$Action, [int]$Status)
    try { & $Action; throw "Expected HTTP $Status" }
    catch {
        $actual = [int]$_.Exception.Response.StatusCode
        if ($actual -ne $Status) { throw }
        return $true
    }
}
function New-TestIdentity([string]$label) {
    $suffix = [Guid]::NewGuid().ToString("N").Substring(0, 12)
    [pscustomobject]@{
        Name = "RelayForge $label"
        Email = "relayforge-$label-$suffix@example.test"
        Password = "Rf!$([Guid]::NewGuid().ToString('N'))aA1"
        Workspace = "$label Workspace $suffix"
    }
}
function Register($identity) {
    $session = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
    $body = @{ full_name=$identity.Name; email=$identity.Email; password=$identity.Password; workspace_name=$identity.Workspace; terms_accepted=$true; website="" } | ConvertTo-Json
    $result = Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/auth/register" -ContentType "application/json" -Body $body -WebSession $session
    [pscustomobject]@{ Session=$session; Csrf=$result.csrf_token; Workspace=$result.workspaces[0].id; User=$result.user.id }
}
function Headers($account) { @{ "x-csrf-token"=$account.Csrf; "x-workspace-id"=$account.Workspace } }
function Create-Job($account, $body) { Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/jobs" -ContentType "application/json" -Headers (Headers $account) -Body ($body|ConvertTo-Json -Depth 8) -WebSession $account.Session }

$firstIdentity = New-TestIdentity "alpha"
$secondIdentity = New-TestIdentity "beta"
$first = Register $firstIdentity
$second = Register $secondIdentity
if ($first.Workspace -eq $second.Workspace) { throw "Workspaces were not isolated" }

$duplicateSafe = Invoke-ExpectedFailure -Status 409 -Action { Register $firstIdentity | Out-Null }
$firstWorkspaces = Invoke-RestMethod -Uri "$ApiUrl/api/v1/auth/me" -Headers @{"x-workspace-id"=$first.Workspace} -WebSession $first.Session
$secondWorkspaces = Invoke-RestMethod -Uri "$ApiUrl/api/v1/auth/me" -Headers @{"x-workspace-id"=$second.Workspace} -WebSession $second.Session
if ($firstWorkspaces.Count -ne 1 -or $secondWorkspaces.Count -ne 1) { throw "New account received unexpected workspace access" }

$job = Create-Job $first @{job_type="report.generate";queue_name="reports";payload=@{values=@(4,8,15,16,23,42)};max_attempts=3}
$deadline = (Get-Date).AddMinutes(2)
do {
    Start-Sleep -Seconds 2
    $jobState = Invoke-RestMethod -Uri "$ApiUrl/api/v1/jobs/$($job.id)" -Headers @{"x-workspace-id"=$first.Workspace} -WebSession $first.Session
} while ($jobState.status -notin @("SUCCEEDED","DEAD_LETTER") -and (Get-Date) -lt $deadline)
if ($jobState.status -ne "SUCCEEDED" -or $null -eq $jobState.result) { throw "Production worker did not persist a successful result" }

$crossTenantDenied = Invoke-ExpectedFailure -Status 404 -Action { Invoke-RestMethod -Uri "$ApiUrl/api/v1/jobs/$($job.id)" -Headers @{"x-workspace-id"=$second.Workspace} -WebSession $second.Session | Out-Null }
$ownerDataDenied = Invoke-ExpectedFailure -Status 404 -Action { Invoke-RestMethod -Uri "$ApiUrl/api/v1/jobs/01a21962-e17f-73c3-b638-7ba72b832388" -Headers @{"x-workspace-id"=$first.Workspace} -WebSession $first.Session | Out-Null }
$webhookDenied = Invoke-ExpectedFailure -Status 403 -Action { Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/webhook-endpoints" -ContentType "application/json" -Headers (Headers $first) -Body (@{name="blocked";url="https://example.com/hook";enabled=$true;event_types=@("test")} | ConvertTo-Json) -WebSession $first.Session | Out-Null }
$inviteDenied = Invoke-ExpectedFailure -Status 403 -Action { Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/workspace/members" -ContentType "application/json" -Headers (Headers $first) -Body (@{email="blocked@example.test";display_name="Blocked";password="Strong!Password123";role="VIEWER"} | ConvertTo-Json) -WebSession $first.Session | Out-Null }

$keys = @()
1..3 | ForEach-Object {
    $created = Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/api-keys" -ContentType "application/json" -Headers (Headers $first) -Body (@{name="Acceptance $_";scopes=@("jobs:read")} | ConvertTo-Json) -WebSession $first.Session
    $keys += $created.api_key.id
}
$apiKeyQuota = Invoke-ExpectedFailure -Status 429 -Action { Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/api-keys" -ContentType "application/json" -Headers (Headers $first) -Body (@{name="Over limit";scopes=@("jobs:read")} | ConvertTo-Json) -WebSession $first.Session | Out-Null }
$keys | ForEach-Object { Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/api-keys/$_/revoke" -Headers (Headers $first) -WebSession $first.Session | Out-Null }

$scheduled = @()
1..5 | ForEach-Object { $scheduled += Create-Job $first @{job_type="report.generate";queue_name="reports";payload=@{values=@($_)};scheduled_at=(Get-Date).ToUniversalTime().AddDays(1).ToString("o");max_attempts=3} }
$activeQuota = Invoke-ExpectedFailure -Status 429 -Action { Create-Job $first @{job_type="report.generate";queue_name="reports";payload=@{values=@(99)};scheduled_at=(Get-Date).ToUniversalTime().AddDays(1).ToString("o");max_attempts=3} | Out-Null }
$scheduled | ForEach-Object { Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/jobs/$($_.id)/cancel" -Headers (Headers $first) -WebSession $first.Session | Out-Null }

$profile = Invoke-RestMethod -Method Put -Uri "$ApiUrl/api/v1/account" -ContentType "application/json" -Headers (Headers $first) -Body (@{display_name="RelayForge Alpha Verified"}|ConvertTo-Json) -WebSession $first.Session
$sessions = Invoke-RestMethod -Uri "$ApiUrl/api/v1/account/sessions" -Headers @{"x-workspace-id"=$first.Workspace} -WebSession $first.Session
Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/auth/logout" -Headers (Headers $first) -WebSession $first.Session | Out-Null
$loginSession = [Microsoft.PowerShell.Commands.WebRequestSession]::new()
$login = Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/auth/login" -ContentType "application/json" -Body (@{email=$firstIdentity.Email;password=$firstIdentity.Password}|ConvertTo-Json) -WebSession $loginSession
if ($login.workspaces[0].id -ne $first.Workspace) { throw "Login returned wrong workspace" }

$deleteHeaders = @{"x-csrf-token"=$second.Csrf;"x-workspace-id"=$second.Workspace}
Invoke-RestMethod -Method Delete -Uri "$ApiUrl/api/v1/account" -ContentType "application/json" -Headers $deleteHeaders -Body (@{password=$secondIdentity.Password;confirmation="DELETE MY ACCOUNT"}|ConvertTo-Json) -WebSession $second.Session | Out-Null
$disabledLogin = Invoke-ExpectedFailure -Status 401 -Action { Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/auth/login" -ContentType "application/json" -Body (@{email=$secondIdentity.Email;password=$secondIdentity.Password}|ConvertTo-Json) | Out-Null }
$firstDeleteHeaders = @{"x-csrf-token"=$login.csrf_token;"x-workspace-id"=$first.Workspace}
Invoke-RestMethod -Method Delete -Uri "$ApiUrl/api/v1/account" -ContentType "application/json" -Headers $firstDeleteHeaders -Body (@{password=$firstIdentity.Password;confirmation="DELETE MY ACCOUNT"}|ConvertTo-Json) -WebSession $loginSession | Out-Null
$firstDisabled = Invoke-ExpectedFailure -Status 401 -Action { Invoke-RestMethod -Method Post -Uri "$ApiUrl/api/v1/auth/login" -ContentType "application/json" -Body (@{email=$firstIdentity.Email;password=$firstIdentity.Password}|ConvertTo-Json) | Out-Null }

[pscustomobject]@{
    RegisteredAccounts = 2
    DistinctWorkspaces = $true
    DuplicateProtection = $duplicateSafe
    RealJobStatus = $jobState.status
    PersistedResult = ($null -ne $jobState.result)
    CrossTenantDenied = $crossTenantDenied
    ExistingOwnerDataDenied = $ownerDataDenied
    OutboundWebhookDenied = $webhookDenied
    MemberInviteDenied = $inviteDenied
    ApiKeyQuotaEnforced = $apiKeyQuota
    ActiveJobQuotaEnforced = $activeQuota
    ProfileUpdated = ($profile.display_name -eq "RelayForge Alpha Verified")
    SessionsVisible = ($sessions.Count -ge 1)
    LogoutLoginPassed = $true
    AccountDisablePassed = ($disabledLogin -and $firstDisabled)
    EnabledTestAccountsRemaining = 0
} | ConvertTo-Json -Compress
