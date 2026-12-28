#Requires -Version 7
# Collects the package and builds the installer, OxiVR-Setup.exe. Needs Inno Setup 6.7 or newer.
#   -Target  folder with the built programs and the files of the Windows App SDK
#   -Out     folder for the installer; the package goes to the new folder <Out>-package beside it
#   -Older   folder for a second installer, which the tests update from. It has the version 0.0.1,
#            some other files and one file more. Its package is <Older>-package.
param(
    [Parameter(Mandatory)][string]$Target,
    [Parameter(Mandatory)][string]$Out,
    [string]$Older
)

$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot
$compiler = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6/ISCC.exe'
if (-not (Test-Path $compiler)) { throw "Inno Setup is missing: $compiler" }
$version = (Select-String '^version = "(.+)"$' (Join-Path $root 'Cargo.toml') | Select-Object -First 1).Matches.Groups[1].Value

function Build-Installer([string]$Package, [string]$Version, [string]$Folder) {
    & $compiler "/DPackage=$Package" "/DVersion=$Version" "/O$Folder" (Join-Path $root 'installer/oxivr.iss')
    if ($LASTEXITCODE -ne 0) { throw "ISCC.exe ended with exit code $LASTEXITCODE" }
}

$Target = (Resolve-Path $Target).ProviderPath
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$package = (New-Item -ItemType Directory "$Out-package").FullName
Copy-Item "$Target/oxivr-app.exe" "$package/oxivr.exe"
Copy-Item "$Target/oxivr-launch.exe", "$Target/oxivr.dll", "$Target/openxr_loader.dll",
    "$Target/oxivr-testgame.exe", "$root/crates/oxivr-app/oxivr.ico", "$root/docs/gry-nieobslugiwane.md", "$root/docs/licencje.md" $package
& (Join-Path $PSScriptRoot 'app-sdk.ps1') -Target $Target -Package $package
Build-Installer $package $version $Out

if ($Older) {
    $Older = (New-Item -ItemType Directory -Force $Older).FullName
    $old = "$Older-package"
    if (Test-Path $old) { throw "$old exists already" }
    Copy-Item -Recurse $package $old
    Set-Content "$old/gry-nieobslugiwane.md" 'An older list.'
    Set-Content "$old/dropped.txt" 'Only this version has this file.'
    # Windows ignores a byte behind the end of a program.
    Add-Content "$old/oxivr.exe", "$old/oxivr-launch.exe", "$old/oxivr.dll" -Value ([byte]0) -AsByteStream
    Build-Installer $old '0.0.1' $Older
}
