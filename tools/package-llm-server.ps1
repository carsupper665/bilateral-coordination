param([Parameter(Mandatory = $true)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$dist = Join-Path $repo 'dist'
$zip = Join-Path $dist "BilateralCoordination-llm-server-$Version-windows-x64.zip"
$stage = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$exe = Join-Path $stage 'llm-server.exe'
$files = @('start-with-ai.cmd', 'start-with-ai.ps1', 'README-AI.txt')
[IO.Directory]::CreateDirectory($stage) | Out-Null
try {
    $old = @($env:CGO_ENABLED, $env:GOOS, $env:GOARCH)
    Push-Location -LiteralPath (Join-Path $repo 'llm_server')
    try {
        $env:CGO_ENABLED = '0'
        $env:GOOS = 'windows'
        $env:GOARCH = 'amd64'
        go build -buildvcs=false -trimpath -o $exe ./cmd/llm-provider-server
        if ($LASTEXITCODE -ne 0) { throw 'Go compilation failed.' }
    } finally {
        $env:CGO_ENABLED, $env:GOOS, $env:GOARCH = $old
        Pop-Location
    }
    foreach ($name in $files) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot "llm-server/$name") -Destination $stage
    }
    [IO.Directory]::CreateDirectory($dist) | Out-Null
    $paths = @($exe) + @($files | ForEach-Object { Join-Path $stage $_ })
    Compress-Archive -LiteralPath $paths -DestinationPath $zip -Force
    Write-Output $zip
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
