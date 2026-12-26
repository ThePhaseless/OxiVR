#Requires -Version 7
# Builds the XRMimic runtime that ci/xrmimic.json names and copies it to -Out.
# XRMimic is a test tool. It is never part of a package for players.
param([Parameter(Mandatory)][string]$Out)

$ErrorActionPreference = 'Stop'

function Assert-ExitCode([string]$Step) {
    if ($LASTEXITCODE -ne 0) { throw "$Step failed with exit code $LASTEXITCODE" }
}

$pin = Get-Content -Raw (Join-Path $PSScriptRoot 'xrmimic.json') | ConvertFrom-Json
if (-not $pin.repository -or $pin.commit -notmatch '^[0-9a-f]{40}$') {
    throw 'ci/xrmimic.json names no XRMimic version yet; see ci/XRMIMIC.md'
}

$Out = (New-Item -ItemType Directory -Force $Out).FullName

# Outside our repository: Cargo and rustup would otherwise apply our .cargo/config.toml and rust-toolchain.toml.
$temp = $env:RUNNER_TEMP ? $env:RUNNER_TEMP : $env:TEMP
$source = (New-Item -ItemType Directory (Join-Path $temp "xrmimic-$(New-Guid)")).FullName
Write-Host "Building XRMimic $($pin.commit) in $source"

Push-Location $source
try {
    git init --quiet
    Assert-ExitCode 'git init'
    git fetch --depth 1 $pin.repository $pin.commit
    Assert-ExitCode 'git fetch'
    git checkout --quiet FETCH_HEAD
    Assert-ExitCode 'git checkout'
    cargo +1.100.1 build --locked --release -p xrmimic-runtime
    Assert-ExitCode 'cargo build'
    Copy-Item 'target/release/xrmimic_runtime.dll', 'LICENSE-MIT', 'LICENSE-APACHE' $Out
}
finally {
    Pop-Location
}
