#Requires -Version 7
# Runs the picture test in Direct3D 12 once more with Windows' debug layer and fails when the layer
# names an error. It writes only for debuggers, so this script listens like one.
#   -Target  folder that ci/setup-windows.ps1 prepared, with XRMimic
param([Parameter(Mandatory)][string]$Target)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -and $env:USERNAME -ne 'WDAGUtilityAccount') {
    throw 'This script changes the settings of Direct3D for this machine, so it runs only on a GitHub Actions runner or in Windows Sandbox.'
}
$Target = (Resolve-Path $Target).ProviderPath

Add-Type -TypeDefinition @'
using System;
using System.IO.MemoryMappedFiles;
using System.Text;
using System.Threading;

public class DebugOutput : IDisposable {
    readonly StringBuilder text = new StringBuilder();
    readonly EventWaitHandle ready = new EventWaitHandle(false, EventResetMode.AutoReset, "DBWIN_BUFFER_READY");
    readonly EventWaitHandle written = new EventWaitHandle(false, EventResetMode.AutoReset, "DBWIN_DATA_READY");
    readonly ManualResetEvent stop = new ManualResetEvent(false);
    readonly MemoryMappedFile buffer = MemoryMappedFile.CreateOrOpen("DBWIN_BUFFER", 4096);
    readonly Thread thread;

    public DebugOutput() {
        thread = new Thread(Listen) { IsBackground = true };
        thread.Start();
    }

    void Listen() {
        using var view = buffer.CreateViewAccessor();
        // The first four bytes are the number of the process.
        var bytes = new byte[4092];
        ready.Set();
        while (WaitHandle.WaitAny(new WaitHandle[] { written, stop }) == 0) {
            view.ReadArray(4, bytes, 0, bytes.Length);
            int end = Array.IndexOf(bytes, (byte)0);
            text.Append(Encoding.ASCII.GetString(bytes, 0, end < 0 ? bytes.Length : end));
            ready.Set();
        }
    }

    public string End() {
        stop.Set();
        thread.Join();
        return text.ToString();
    }

    public void Dispose() { stop.Set(); }
}
'@

d3dconfig apps --add (Join-Path $Target 'oxivr-testgame.exe') | Out-Null
if ($LASTEXITCODE -ne 0) { throw "d3dconfig apps failed with exit code $LASTEXITCODE" }
d3dconfig debug-layer debug-layer-mode=force-on | Out-Null
if ($LASTEXITCODE -ne 0) { throw "d3dconfig debug-layer failed with exit code $LASTEXITCODE" }

$output = [DebugOutput]::new()
& (Join-Path $Target 'e2e.exe') --ignored --test-threads=1 graphics::d3d12_picture
$code = $LASTEXITCODE
$text = $output.End()
Set-Content (Join-Path $Target 'e2e/runs/d3d12-debug-layer.txt') $text
if ($code -ne 0) { throw "e2e.exe ended with exit code $code" }
# Without any line of the layer, silence would prove nothing.
if ($text -notmatch 'D3D12 WARNING') { throw 'The debug layer of Direct3D 12 said nothing, so it was not on.' }
$errors = $text -split "`n" -match 'D3D12 (ERROR|CORRUPTION)'
if ($errors) {
    $errors | Select-Object -First 20
    throw "The debug layer of Direct3D 12 names $(@($errors).Count) errors."
}
'No error of the Direct3D 12 debug layer.'
