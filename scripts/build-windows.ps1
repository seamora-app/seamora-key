param(
    [ValidateSet("Lite", "Pro", "Both")]
    [string]$Edition = "Lite",
    [switch]$SkipTests,
    [switch]$Clean
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Dist = Join-Path $Root "dist"
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "target" }

function Build-OneEdition {
    param(
        [string]$PkgName,
        [string]$Profile
    )

    $OutExe = Join-Path $Dist "$PkgName.exe"
    $HashFile = Join-Path $Dist "$PkgName.exe@Hash.txt"

    Write-Host "==> Building $PkgName.exe (profile: $Profile)..."
    cargo build -p $PkgName --profile $Profile
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    New-Item -ItemType Directory -Force -Path $Dist | Out-Null
    Copy-Item -Force (Join-Path $TargetDir "$Profile\$PkgName.exe") $OutExe
    Copy-Item -Force (Join-Path $Root "LICENSE") (Join-Path $Dist "LICENSE")

    $hash = (Get-FileHash -Algorithm SHA256 $OutExe).Hash
    "$hash  $PkgName.exe" | Set-Content -Encoding UTF8 $HashFile
    Write-Host "==> Built: $OutExe"
    Write-Host "==> SHA256: $hash"
}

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

    if ($Edition -eq "Lite" -or $Edition -eq "Both") {
        Build-OneEdition -PkgName "seamora-key" -Profile "release-lite"
    }
    if ($Edition -eq "Pro" -or $Edition -eq "Both") {
        Build-OneEdition -PkgName "seamora-key-pro" -Profile "release-pro"
    }
} finally {
    Pop-Location
}
