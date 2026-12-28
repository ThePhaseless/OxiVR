#Requires -Version 7
# Prepares the folder of the built programs for the end-to-end tests of oxivr-testgame.
#   -Target        folder with oxivr.dll and the programs; the Khronos OpenXR loader goes there
#   -XRMimic       folder with xrmimic_runtime.dll; makes it the OpenXR runtime of this machine
#   -Mesa          opengl or vulkan; puts Mesa's software drivers beside the programs, for vulkan also
#                  the Vulkan loader, makes Mesa's Vulkan driver known to this machine and turns
#                  the developer mode on
#   -DownloadOnly  only gets the loader; writes nothing to the registry
param(
    [Parameter(Mandatory)][string]$Target,
    [string]$XRMimic,
    [ValidateSet('opengl', 'vulkan')][string]$Mesa,
    [switch]$DownloadOnly
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Target = (Resolve-Path $Target).ProviderPath
$release = 'https://github.com/KhronosGroup/OpenXR-SDK-Source/releases/download/release-1.1.65'

# Hosted runners run elevated. An elevated process ignores XR_RUNTIME_JSON, XR_ENABLE_API_LAYERS and
# LIBOVR_DLL_DIR, so the tests need these values in HKLM.
function Set-MachineValue([string]$View, [string]$Key, [string]$Name, $Value, [string]$Kind) {
    $root = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', $View)
    $opened = $root.CreateSubKey($Key)
    $opened.SetValue($Name, $Value, $Kind)
    $opened.Dispose()
    $root.Dispose()
}

function Get-OculusBase {
    $root = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry32')
    $opened = $root.OpenSubKey($oculusKey)
    if ($opened) {
        $opened.GetValue('Base')
        $opened.Dispose()
    }
    $root.Dispose()
}

$oculusKey = 'SOFTWARE\Oculus VR, LLC\Oculus'
$oculusBase = Join-Path $Target 'e2e\Oculus\'

# All refusals come before the first change.
if ($Mesa -and $DownloadOnly) { throw '-Mesa and -DownloadOnly do not go together.' }
if (-not $DownloadOnly) {
    if ($env:GITHUB_ACTIONS -ne 'true' -and $env:USERNAME -ne 'WDAGUtilityAccount') {
        throw 'This script changes HKLM, so it runs only on a GitHub Actions runner or in Windows Sandbox. Use -DownloadOnly elsewhere.'
    }
    $user = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    if (-not $user.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'This runner is not elevated, so HKLM cannot be written.'
    }
    $existing = Get-OculusBase
    if ($existing -and $existing -ne $oculusBase) {
        throw "The Oculus software is installed in $existing; its registry value Base stays as it is."
    }
}

$temp = $env:RUNNER_TEMP ? $env:RUNNER_TEMP : $env:TEMP
$work = (New-Item -ItemType Directory (Join-Path $temp "openxr-$(New-Guid)")).FullName

# Gets an archive, checks it and unpacks it. Returns the folder.
function Get-Release([string]$Url, [string]$Sha256) {
    $File = Split-Path -Leaf $Url
    # Expand-Archive accepts only the ending .zip; a .nupkg is a zip file too.
    $archive = Join-Path $work "$File.zip"
    Invoke-WebRequest $Url -OutFile $archive
    $actual = (Get-FileHash $archive -Algorithm SHA256).Hash
    if ($actual -ne $Sha256) { throw "$File has the SHA-256 $actual, expected $Sha256" }
    $folder = Join-Path $work $File
    if ($File.EndsWith('.7z')) {
        7z x -y "-o$folder" $archive | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "7z cannot unpack ${File}: exit code $LASTEXITCODE" }
    } else {
        Expand-Archive $archive $folder
    }
    $folder
}

$loader = Get-Release "$release/OpenXR.Loader.1.1.65.nupkg" '05638c526f07ba3a5f1084bbc3308d654d5167f844ffa1e35515325cb72e0c34'
Copy-Item (Join-Path $loader 'native/x64/release/bin/openxr_loader.dll') $Target

if (-not $DownloadOnly) {
    Set-MachineValue 'Registry32' $oculusKey 'Base' $oculusBase 'String'

    if ($XRMimic) {
        $runtime = Join-Path (Resolve-Path $XRMimic).ProviderPath 'xrmimic_runtime.dll'
        # Names a missing system DLL here and not deep in a test.
        try { [void][System.Runtime.InteropServices.NativeLibrary]::Load($runtime) }
        catch { throw "Windows cannot load ${runtime}: $($_.Exception.Message)" }

        $tools = Get-Release "$release/openxr_loader_windows-1.1.65.zip" '859d7de35b7a968112db770b09ed8bddeed3cb16fd8ae070643a857676bea6fd'
        Copy-Item (Join-Path $tools 'x64/bin/api_layers/XrApiLayer_core_validation.dll') $Target

        $runtimeManifest = Join-Path $Target 'xrmimic-runtime.json'
        [ordered]@{
            file_format_version = '1.0.0'
            runtime = [ordered]@{ library_path = $runtime }
        } | ConvertTo-Json | Set-Content $runtimeManifest

        $layerManifest = Join-Path $Target 'core_validation.json'
        [ordered]@{
            file_format_version = '1.0.0'
            api_layer = [ordered]@{
                name = 'XR_APILAYER_LUNARG_core_validation'
                library_path = Join-Path $Target 'XrApiLayer_core_validation.dll'
                api_version = '1.1'
                implementation_version = '1'
                description = 'Khronos validation of OpenXR calls'
                # The loader refuses an implicit layer without this field.
                disable_environment = 'OXIVR_DISABLE_CORE_VALIDATION'
            }
        } | ConvertTo-Json | Set-Content $layerManifest

        $openxr = 'SOFTWARE\Khronos\OpenXR\1'
        Set-MachineValue 'Registry64' $openxr 'ActiveRuntime' $runtimeManifest 'String'
        # Implicit, because the loader ignores the variable that enables a layer in elevated processes.
        Set-MachineValue 'Registry64' "$openxr\ApiLayers\Implicit" $layerManifest 0 'DWord'
    }

    if ($Mesa) {
        $drivers = Get-Release 'https://github.com/pal1000/mesa-dist-win/releases/download/26.3.3/mesa3d-26.3.3-release-msvc.7z' '13e1eac06eae95235d9fc539479e76249aae620073db2a9f3724c25a4d92f48c'
        Copy-Item (Join-Path $drivers 'x64/*') $Target
    }
    if ($Mesa -eq 'vulkan') {
        $loader = Get-Release 'https://sdk.lunarg.com/sdk/download/1.4.370.0/windows/VulkanRT-X64-1.4.370.0-Components.zip' 'c6da9e9a9cd77302e93fa4d1c5e1bbe7587abad80108d5dbebebe0d9ee9dd82f'
        Copy-Item (Join-Path $loader 'VulkanRT-X64-1.4.370.0-Components/x64/vulkan-1.dll') $Target
        # Of Mesa's drivers only the one on Direct3D 12, whose adapter Direct3D 11 can use too. In the
        # registry, because the loader ignores VK_DRIVER_FILES in elevated processes.
        $driver = (Resolve-Path (Join-Path $Target 'dzn_icd.x86_64.json')).ProviderPath
        Set-MachineValue 'Registry64' 'SOFTWARE\Khronos\Vulkan\Drivers' $driver 0 'DWord'
        # The developer mode of Windows, without which Direct3D 12 refuses unsigned shaders. The tests
        # ask Mesa for them; see `VULKAN` in tests/e2e/main.rs.
        Set-MachineValue 'Registry64' 'SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock' 'AllowDevelopmentWithoutDevLicense' 1 'DWord'
    }
}

Remove-Item -Recurse -Force $work
