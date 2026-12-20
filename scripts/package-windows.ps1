# Builds dist\Mostrazo-<version>-x64.msi (per-user installer) and the portable exe.
# Needs the WiX Toolset 3 (candle.exe, light.exe): pass its folder with -WixBin.
# -BinDir: package an already built mostrazo.exe from this folder instead of building it.
param([Parameter(Mandatory)][string]$WixBin, [string]$BinDir = "")
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $root
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([0-9.]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

if (-not $BinDir) {
    # cargo writes its progress to stderr; failures are caught by the exit code
    $ErrorActionPreference = "Continue"
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $ErrorActionPreference = "Stop"
    $BinDir = "target\release"
}
$BinDir = (Resolve-Path $BinDir).Path

New-Item -ItemType Directory -Force target\wix, dist | Out-Null
& (Join-Path $WixBin candle.exe) -nologo -arch x64 -ext WixUIExtension `
    "-dVersion=$version" "-dRepoDir=$root" "-dBinDir=$BinDir" -out target\wix\mostrazo.wixobj packaging\windows\mostrazo.wxs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
& (Join-Path $WixBin light.exe) -nologo -spdb -ext WixUIExtension -cultures:en-us `
    -out "dist\Mostrazo-$version-x64.msi" target\wix\mostrazo.wixobj
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Copy-Item (Join-Path $BinDir mostrazo.exe) "dist\Mostrazo-$version-x64-portable.exe"
Get-ChildItem dist | Select-Object Name, Length
