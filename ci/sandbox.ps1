#Requires -Version 7
# Runs the end-to-end tests in Windows Sandbox, a clean Windows that is gone after its window closes.
# So the tests may change the registry, the theme and the default OpenXR runtime.
#   -Package  folder with target\debug (the programs, e2e.exe and the files of the Windows App SDK),
#             xrmimic-dist and ci
#   -Out      folder for the results
#   -Tests    groups of tests; those of graphics:: that need Mesa do not run here
#   -Inside   the part that runs in the sandbox
param(
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$Out,
    [string[]]$Tests = @('swap::', 'library::', 'window::', 'xr::', 'runtime::', 'graphics::d3d12'),
    [switch]$Inside
)

$ErrorActionPreference = 'Stop'

if (-not $Inside) {
    $tool = Join-Path $env:SystemRoot 'System32\WindowsSandbox.exe'
    if (-not (Test-Path $tool)) { throw 'Windows Sandbox is not turned on.' }
    if (Get-Process WindowsSandbox* -ErrorAction SilentlyContinue) { throw 'Another sandbox is open.' }
    $Package = (Resolve-Path $Package).ProviderPath
    $Out = (New-Item -ItemType Directory -Force $Out).FullName
    if (Get-ChildItem $Out) { throw "$Out is not empty." }
    # The sandbox has neither the VC++ runtime nor this PowerShell.
    $system = New-Item -ItemType Directory -Force (Join-Path $Package 'system')
    foreach ($file in 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll') {
        Copy-Item "$env:SystemRoot\System32\$file" $system
    }
    # The sandbox cannot open a PowerShell from the Microsoft Store, whose folder is protected.
    $shell = $PSHOME
    if ($shell -like '*\WindowsApps\*') {
        $shell = "$Package-pwsh"
        if (-not (Test-Path $shell)) { Copy-Item -Recurse $PSHOME $shell }
    }
    $folder = { param($from, $to, $readOnly) @"
    <MappedFolder>
      <HostFolder>$([Security.SecurityElement]::Escape($from))</HostFolder>
      <SandboxFolder>$to</SandboxFolder>
      <ReadOnly>$readOnly</ReadOnly>
    </MappedFolder>
"@ }
    $list = ($Tests | ForEach-Object { "'$_'" }) -join ','
    $start = "C:\pwsh\pwsh.exe -NoProfile -ExecutionPolicy Bypass -Command `"& C:\package\ci\sandbox.ps1 -Inside -Package C:\package -Out C:\out -Tests $list`""
    $file = Join-Path $Out 'oxivr.wsb'
    Set-Content $file @"
<Configuration>
  <VGpu>Disable</VGpu>
  <Networking>Default</Networking>
  <MemoryInMB>8192</MemoryInMB>
  <MappedFolders>
$(& $folder $Package 'C:\package' 'true')
$(& $folder $Out 'C:\out' 'false')
$(& $folder $shell 'C:\pwsh' 'true')
  </MappedFolders>
  <LogonCommand><Command>$([Security.SecurityElement]::Escape($start))</Command></LogonCommand>
</Configuration>
"@
    Start-Process $tool "`"$file`""
    # The whole run takes about 8 minutes, the start of the sandbox about 1.
    $end = [DateTime]::Now.AddMinutes(20)
    $opened = [DateTime]::Now.AddMinutes(1)
    $why = 'time is over'
    while ([DateTime]::Now -lt $end) {
        if (Test-Path "$Out\done.txt") { $why = 'done'; break }
        if ([DateTime]::Now -gt $opened -and -not (Get-Process WindowsSandbox* -ErrorAction SilentlyContinue)) {
            $why = 'the sandbox was closed'; break
        }
        Start-Sleep 2
    }
    # It shuts itself down after its last file. Its window alone would leave the virtual machine
    # behind, and that one keeps every later sandbox from starting.
    $end = [DateTime]::Now.AddMinutes(1)
    while ($why -eq 'done' -and [DateTime]::Now -lt $end -and (Get-Process WindowsSandbox* -ErrorAction SilentlyContinue)) {
        Start-Sleep 1
    }
    if (Get-Process WindowsSandbox* -ErrorAction SilentlyContinue) {
        Get-Process WindowsSandbox* | Stop-Process -Force
        Write-Warning 'The sandbox had to be ended. If the next one does not start, restart Windows.'
    }
    "ended: $why"
    if (Test-Path "$Out\done.txt") { Get-Content "$Out\done.txt" }
    if ($why -ne 'done' -or (Select-String -Quiet 'FAILED|error' "$Out\done.txt")) { exit 1 }
    exit 0
}

if ($env:USERNAME -ne 'WDAGUtilityAccount') { throw 'This part runs only in Windows Sandbox.' }
$summary = @()
try {
    # Tests ask for the volume of their folder, and a mapped folder has none.
    $root = 'C:\oxivr'
    Copy-Item -Recurse $Package $root
    Copy-Item "$root\system\*" "$env:SystemRoot\System32"
    $target = "$root\target\debug"
    $env:OXIVR_TEST_TARGET = $target
    Set-Location $root
    & "$root\ci\setup-windows.ps1" -Target $target *> "$Out\setup.txt"
    $hasRuntime = $false
    foreach ($group in $Tests) {
        if (-not $hasRuntime -and $group -match '^(xr|runtime|graphics)') {
            & "$root\ci\setup-windows.ps1" -Target $target -XRMimic "$root\xrmimic-dist" *>> "$Out\setup.txt"
            $hasRuntime = $true
        }
        $name = $group -replace '\W+', '-'
        & "$target\e2e.exe" --ignored --test-threads=1 $group *> "$Out\$name.txt"
        $code = $LASTEXITCODE
        $line = Select-String 'test result:' "$Out\$name.txt" | Select-Object -Last 1
        $summary += "$group exit code $code; $($line.Line)"
        if ($code -ne 0) { $summary[-1] += ' FAILED' }
    }
    Add-Type -AssemblyName System.Drawing
    foreach ($file in Get-ChildItem "$target\e2e\runs\window*\*.bmp", "$target\e2e\runs\runtime*\*.bmp") {
        $bitmap = [System.Drawing.Bitmap]::new($file.FullName)
        $bitmap.Save("$Out\$($file.BaseName).png", [System.Drawing.Imaging.ImageFormat]::Png)
        $bitmap.Dispose()
        Remove-Item $file
    }
    Copy-Item -Recurse "$target\e2e\runs" "$Out\runs"
} catch {
    $summary += "error: $_ $($_.ScriptStackTrace)"
}
# Under another name first, so that the other side never reads half of it.
Set-Content "$Out\summary.txt" $summary
Rename-Item "$Out\summary.txt" 'done.txt'
shutdown /s /t 5
