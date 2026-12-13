param([Parameter(Mandatory = $true)][ValidatePattern('^[0-9A-Za-z][0-9A-Za-z._-]*$')][string]$Version)
$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($env:LIBTORCH)) { throw 'Set LIBTORCH to the torch directory for PyTorch 2.8.0 cu126.' }
$c10 = Join-Path $env:LIBTORCH 'lib/c10.dll'
if (-not (Test-Path $c10 -PathType Leaf)) { throw "Missing c10.dll: $c10" }
$repo = Split-Path $PSScriptRoot -Parent
$release = Join-Path $repo 'target/release'
foreach ($required in @('ui.exe', 'DirectML.dll')) {
    if (-not (Test-Path (Join-Path $release $required) -PathType Leaf)) { throw "Missing required release file: $release/$required. Build the release first." }
}
$dist = Join-Path $repo 'dist'
$stage = Join-Path ([System.IO.Path]::GetTempPath()) ([System.Guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path (Join-Path $stage 'models') -Force | Out-Null
try {
    Copy-Item (Join-Path $release 'ui.exe') (Join-Path $stage 'BilateralCoordination.exe')
    Copy-Item $c10 $stage
    Get-ChildItem $release -File | Where-Object { $_.Name -eq 'DirectML.dll' -or $_.Name -like 'onnxruntime*.dll' } | ForEach-Object {
        Copy-Item $_.FullName $stage
    }
    foreach ($model in @('yolo11n-pose.onnx', 'yolo11n-pose.torchscript')) {
        Copy-Item (Join-Path $repo "models/$model") (Join-Path $stage 'models')
    }
    Copy-Item (Join-Path $PSScriptRoot 'release-README.txt') $stage
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $zip = Join-Path $dist "BilateralCoordination-$Version-windows-x64.zip"
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
    Write-Output $zip
} finally {
    Remove-Item $stage -Recurse -Force
}
