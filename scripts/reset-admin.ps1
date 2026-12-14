# Run on the PC hosting Keepsake. Never put the password on the command line.
param(
    [string]$DataDir = "$env:LOCALAPPDATA\Keepsake",
    [ValidateRange(1,65535)][int]$Port = 8470
)
$ErrorActionPreference = 'Stop'
$file = Join-Path $DataDir 'admin-reset.code'
if (-not (Test-Path -LiteralPath (Join-Path $DataDir 'photofinder.db') -PathType Leaf)) {
    throw 'No Keepsake database here. Check -DataDir.'
}
$secret = Read-Host 'New admin password (at least 8 characters)' -AsSecureString
$code = [guid]::NewGuid().ToString('N')
$request = [Net.WebRequest]::Create("http://127.0.0.1:$Port/admin/api/reset-password")
$request.Proxy = $null
$request.AllowAutoRedirect = $false
$request.Method = 'POST'
$request.Headers['X-Keepsake-Reset'] = $code
$request.ContentType = 'application/json'
$password = [Net.NetworkCredential]::new('', $secret).Password
$bytes = [Text.Encoding]::UTF8.GetBytes((@{password=$password} | ConvertTo-Json -Compress))
$request.ContentLength = $bytes.Length
try {
    [IO.File]::WriteAllText($file, $code)
    $stream = $request.GetRequestStream()
    try { $stream.Write($bytes, 0, $bytes.Length) } finally { $stream.Dispose() }
    $response = $request.GetResponse()
    try {
        if ([int]$response.StatusCode -ne 204) { throw 'Unexpected response from Keepsake.' }
    } finally { $response.Dispose() }
    Write-Host "Password reset. Sign in at http://127.0.0.1:$Port/admin/"
} finally {
    if ([IO.File]::Exists($file) -and [IO.File]::ReadAllText($file) -eq $code) {
        [IO.File]::Delete($file)
    }
}
