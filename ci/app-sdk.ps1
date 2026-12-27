#Requires -Version 7
# Looks after the files of the Windows App SDK that the window needs beside its exe. The build puts
# more of them there than a player gets, and ci/windows-app-sdk/files.txt names those that count.
#   -Target   folder with the built programs. Every listed file must be there, unchanged. Without
#             -Package the other files of the SDK go, so that the tests run on what a player gets.
#   -Package  folder for players; gets the listed files and the texts of Microsoft
param(
    [Parameter(Mandatory)][string]$Target,
    [string]$Package
)

$ErrorActionPreference = 'Stop'

$Target = (Resolve-Path $Target).ProviderPath
$own = Join-Path $PSScriptRoot 'windows-app-sdk'
# A line is a SHA-256 and a path.
$listed = foreach ($line in Get-Content (Join-Path $own 'files.txt')) {
    $hash, $path = $line -split ' ', 2
    $file = Join-Path $Target $path
    if (-not (Test-Path $file -PathType Leaf)) { throw "$path of the Windows App SDK is missing in $Target" }
    $actual = (Get-FileHash $file -Algorithm SHA256).Hash
    if ($actual -ne $hash) { throw "$path has the SHA-256 $actual, expected $hash" }
    $path
}
if (-not $listed) { throw 'files.txt names no file' }

if ($Package) {
    $Package = (Resolve-Path $Package).ProviderPath
    foreach ($path in $listed) {
        $copy = Join-Path $Package $path
        New-Item -ItemType Directory -Force (Split-Path $copy) | Out-Null
        Copy-Item (Join-Path $Target $path) $copy
    }
    $texts = New-Item -ItemType Directory -Force (Join-Path $Package 'Windows App SDK')
    Copy-Item (Join-Path $own 'license.txt'), (Join-Path $own 'NOTICE.txt') $texts
    "Copied $(@($listed).Count) files of the Windows App SDK."
    return
}

# In the folder itself and in the folders of the languages, which lie directly below it.
$others = @(Get-ChildItem $Target -File -Depth 1 | Where-Object {
        ($_.Name -like 'Microsoft.*' -or $_.Extension -in '.pri', '.mui') -and
        [IO.Path]::GetRelativePath($Target, $_.FullName).Replace('\', '/') -notin $listed
    })
$others | Remove-Item
$others.Directory | Sort-Object -Unique FullName | Where-Object { -not (Get-ChildItem $_ -Force) } | Remove-Item
"Removed $($others.Count) other files of the Windows App SDK."
