param(
    [string]$Version = "2026.12.18.0",
    [string]$X64Exe = "dist\seamora-key.exe",
    [string]$Arm64Exe = "dist\seamora-key-arm64.exe",
    [string]$OutDir = "dist\msix"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot

$SdkBin = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin" -Directory |
    Where-Object { $_.Name -match '^10\.0\.' -and (Test-Path (Join-Path $_.FullName "x64\makeappx.exe")) } |
    Sort-Object Name -Descending |
    Select-Object -First 1
if (-not $SdkBin) {
    throw "Windows 10/11 SDK with makeappx.exe not found."
}
$MakeAppx = Join-Path $SdkBin.FullName "x64\makeappx.exe"
$MakePri = Join-Path $SdkBin.FullName "x64\makepri.exe"
Write-Host "==> Using Windows SDK: $($SdkBin.Name)"

Push-Location $Root
try {
    $OutFull = Join-Path $Root $OutDir
    $StageRoot = Join-Path $OutFull "stage"
    if (Test-Path $OutFull) { Remove-Item -Recurse -Force $OutFull }
    New-Item -ItemType Directory -Force -Path $StageRoot | Out-Null

    $Template = Get-Content -Raw -Encoding UTF8 (Join-Path $Root "packaging\msix\AppxManifest.template.xml")
    $AssetsSrc = Join-Path $Root "packaging\msix\Assets"

    function Pack-Arch {
        param([string]$Arch, [string]$ExeRel)
        $ExePath = Join-Path $Root $ExeRel
        if (-not (Test-Path $ExePath)) {
            throw "Missing executable for ${Arch}: $ExePath"
        }
        $Dir = Join-Path $StageRoot $Arch
        New-Item -ItemType Directory -Force -Path (Join-Path $Dir "Assets") | Out-Null
        Copy-Item -Force $ExePath (Join-Path $Dir "seamora-key.exe")
        Copy-Item -Force (Join-Path $Root "LICENSE") (Join-Path $Dir "LICENSE")
        Copy-Item -Force (Join-Path $AssetsSrc "*") (Join-Path $Dir "Assets\")

        $Manifest = $Template.Replace("{{VERSION}}", $Version).Replace("{{ARCH}}", $Arch)
        $ManifestPath = Join-Path $Dir "AppxManifest.xml"
        [System.IO.File]::WriteAllText($ManifestPath, $Manifest, (New-Object System.Text.UTF8Encoding($false)))

        # Generate a single merged resources.pri (disable autoResourcePackage splitting so no orphan
        # resources.scale-200.pri files are emitted inside the architecture .msix packages).
        $PriCfg = Join-Path $StageRoot "priconfig-$Arch.xml"
        & $MakePri createconfig /cf $PriCfg /dq "vi-VN_scale-100" /o | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "makepri createconfig failed for $Arch" }
        $PriXml = Get-Content -Raw -Encoding UTF8 $PriCfg
        $PriXml = [regex]::Replace($PriXml, '(?s)<packaging>.*?</packaging>', '')
        [System.IO.File]::WriteAllText($PriCfg, $PriXml, (New-Object System.Text.UTF8Encoding($false)))
        & $MakePri new /pr $Dir /cf $PriCfg /mn $ManifestPath /of (Join-Path $Dir "resources.pri") /o | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "makepri new failed for $Arch" }

        $OutMsix = Join-Path $OutFull "SeamoraKey_${Version}_${Arch}.msix"
        & $MakeAppx pack /d $Dir /p $OutMsix /o /v | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "makeappx pack failed for $Arch" }
        return $OutMsix
    }

    $X64Msix = Pack-Arch -Arch "x64" -ExeRel $X64Exe
    $Packages = @($X64Msix)
    if (Test-Path (Join-Path $Root $Arm64Exe)) {
        $Arm64Msix = Pack-Arch -Arch "arm64" -ExeRel $Arm64Exe
        $Packages += $Arm64Msix
    }

    $MapLines = @("[Files]")
    foreach ($p in $Packages) {
        $leaf = Split-Path -Leaf $p
        $MapLines += "`"$p`" `"$leaf`""
    }
    $MapPath = Join-Path $StageRoot "bundle.map"
    [System.IO.File]::WriteAllLines($MapPath, $MapLines, (New-Object System.Text.UTF8Encoding($false)))

    $BundleOut = Join-Path $OutFull "seamora-key-$Version.msixbundle"
    & $MakeAppx bundle /f $MapPath /p $BundleOut /o /v | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "makeappx bundle failed" }

    $Hash = (Get-FileHash -Algorithm SHA256 $BundleOut).Hash
    Write-Host "==> Built MSIX Bundle: $BundleOut"
    Write-Host "==> SHA256: $Hash"
} finally {
    Pop-Location
}
