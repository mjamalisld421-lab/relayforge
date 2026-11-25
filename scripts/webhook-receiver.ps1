[CmdletBinding()]
param(
    [string]$Prefix = "http://127.0.0.1:38080/",
    [Parameter(Mandatory)]
    [string]$OutputPath
)

$ErrorActionPreference = "Stop"
$listener = [System.Net.HttpListener]::new()
$listener.Prefixes.Add($Prefix)
try {
    $listener.Start()
    $context = $listener.GetContext()
    $reader = [System.IO.StreamReader]::new(
        $context.Request.InputStream,
        $context.Request.ContentEncoding
    )
    try {
        $body = $reader.ReadToEnd()
    }
    finally {
        $reader.Dispose()
    }
    $record = [ordered]@{
        body = $body
        event_id = $context.Request.Headers["X-RelayForge-Event-Id"]
        delivery_id = $context.Request.Headers["X-RelayForge-Delivery-Id"]
        timestamp = $context.Request.Headers["X-RelayForge-Timestamp"]
        signature = $context.Request.Headers["X-RelayForge-Signature"]
        idempotency_key = $context.Request.Headers["Idempotency-Key"]
    }
    $record | ConvertTo-Json | Set-Content -LiteralPath $OutputPath -Encoding utf8
    $responseBytes = [System.Text.Encoding]::UTF8.GetBytes('{"accepted":true}')
    $context.Response.StatusCode = 200
    $context.Response.ContentType = "application/json"
    $context.Response.ContentLength64 = $responseBytes.Length
    $context.Response.OutputStream.Write($responseBytes, 0, $responseBytes.Length)
    $context.Response.Close()
}
finally {
    $listener.Stop()
    $listener.Close()
}
