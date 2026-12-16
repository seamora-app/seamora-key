param(
    [switch]$SkipTests,
    [switch]$Clean
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Dist = Join-Path $Root "dist"
$OutExe = Join-Path $Dist "seamora-key.exe"
$HashFile = Join-Path $Dist "seamora-key.exe@Hash.txt"

Push-Location $Root
try {
    if ($Clean -and (Test-Path $Dist)) {
        Remove-Item -Recurse -Force $Dist
    }

    if (-not $SkipTests) {
        Write-Host "==> Running workspace tests (release)..."
        cargo test --workspace --release
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "==> Building seamora-key.exe (release)..."
    cargo build -p seamora-key --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    New-Item -ItemType Directory -Force -Path $Dist | Out-Null
    Copy-Item -Force (Join-Path $Root "target\release\seamora-key.exe") $OutExe
    Copy-Item -Force (Join-Path $Root "LICENSE") (Join-Path $Dist "LICENSE")

    $hash = (Get-FileHash -Algorithm SHA256 $OutExe).Hash
    "$hash  seamora-key.exe" | Set-Content -Encoding UTF8 $HashFile
    Write-Host "==> Built: $OutExe"
    Write-Host "==> SHA256: $hash"
} finally {
    Pop-Location
}
