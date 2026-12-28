#Requires -Version 7
# Turns the pictures that the end-to-end tests have taken of windows into PNGs.
#   -Runs  folder with a folder for each test; the turned pictures go away there
#   -Out   folder for the PNGs
param(
    [Parameter(Mandatory)][string]$Runs,
    [Parameter(Mandatory)][string]$Out
)

$ErrorActionPreference = 'Stop'

# CI asks also after a failure, and then maybe no test has run.
if (-not (Test-Path $Runs)) { return }
$Out = (New-Item -ItemType Directory -Force $Out).FullName
Add-Type -AssemblyName System.Drawing
# The two others show what a game draws. They have the same name in every test.
foreach ($file in Get-ChildItem "$Runs/*/*.bmp" -Exclude 'eyes.bmp', 'mirror.bmp') {
    $bitmap = [System.Drawing.Bitmap]::new($file.FullName)
    $bitmap.Save("$Out/$($file.BaseName).png", [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    Remove-Item $file
}
