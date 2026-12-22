[CmdletBinding()]
param(
    [ValidateSet("x64","arm64")]
    [string]$Arch,
    [switch]$SkipTests,
    [switch]$Clean
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Dist = Join-Path $Root "dist"
Push-Location $Root
try {
    if (-not $SkipTests) {
        cargo test --locked --workspace --release
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $Version = ($metadata.packages | Where-Object { $_.name -eq 'cakcak' }).version
    if (-not $Version) { throw "Missing cakcak package version" }

    $targets = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }
    $hostTriple = (rustc -vV | Where-Object { $_ -like 'host: *' }) -replace '^host: ', ''
    if (-not $Arch) {
        $Arch = $targets.Keys | Where-Object { $targets[$_] -eq $hostTriple }
        if (-not $Arch) { throw "Unsupported Rust host: $hostTriple" }
    }
    $target = $targets[$Arch]
    $buildArgs = @('build', '--locked', '-p', 'cakcak', '--profile', 'distribution')
    $output = $metadata.target_directory
    if ($target -ne $hostTriple -or $env:CARGO_BUILD_TARGET) {
        $buildArgs += @('--target', $target)
        $output = Join-Path $output $target
    }
    cargo @buildArgs
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $built = Join-Path $output "distribution\cakcak.exe"
    $ExeName = if ($Arch -eq 'arm64') { 'CakCak-arm64.exe' } else { 'CakCak.exe' }
    $OutExe = Join-Path $Dist $ExeName
    $OutZip = Join-Path $Dist "cakcak-$Version-windows-$Arch.zip"
    New-Item -ItemType Directory -Force -Path $Dist | Out-Null
    if ($Clean) {
        foreach ($file in @($OutExe, $OutZip, "$OutExe@Hash.txt", "$OutZip.sha256")) {
            if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Force }
        }
    }
    Copy-Item -Force -LiteralPath $built -Destination $OutExe
    Copy-Item -Force -LiteralPath "$Root\LICENSE" -Destination $Dist
    $stage = Join-Path $Dist ([guid]::NewGuid().ToString())
    New-Item -ItemType Directory -Path $stage | Out-Null
    try {
        Copy-Item -LiteralPath $OutExe -Destination "$stage\CakCak.exe"
        Copy-Item -LiteralPath "$Root\LICENSE" -Destination $stage
        Compress-Archive -LiteralPath @("$stage\CakCak.exe", "$stage\LICENSE") -DestinationPath $OutZip -Force
    } finally {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    foreach ($file in @($OutExe, $OutZip)) {
        $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash
        $hashFile = if ($file -eq $OutExe) { "$file@Hash.txt" } else { "$file.sha256" }
        "$digest  $(Split-Path -Leaf $file)`n" | Set-Content -NoNewline -Encoding ASCII -LiteralPath $hashFile
        Write-Host "Built $file ($digest)"
    }
} finally {
    Pop-Location
}
