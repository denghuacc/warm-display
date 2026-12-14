# Optional local build-environment repair for WarmDisplay.
#
# This machine's Visual Studio BuildTools install has MSVC but its Windows SDK
# files (Lib/Include/bin/rc.exe) are missing, so linking fails. This script
# downloads Microsoft's official Windows SDK BuildTools NuGet package into the
# user profile and runs cargo test plus the Tauri release build with RC, LIB and
# PATH pointing at the extracted tools. No administrator rights, no system
# changes, nothing installed outside %LOCALAPPDATA% and %TEMP%.
#
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\fix-windows-sdk.ps1

$ErrorActionPreference = 'Stop'

$Project = Split-Path -Parent $PSScriptRoot
$SdkRoot = Join-Path $env:LOCALAPPDATA 'warm-display-sdk'

function Find-MsvcDir {
  $vswhere = 'C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe'
  if (Test-Path $vswhere) {
    $install = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($install) {
      $tools = Join-Path $install 'VC\Tools\MSVC'
      if (Test-Path $tools) {
        return (Get-ChildItem $tools -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
      }
    }
  }
  $fallback = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC'
  if (Test-Path $fallback) {
    return (Get-ChildItem $fallback -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
  }
  throw 'Cannot locate the MSVC toolchain.'
}

$MsvcDir = Find-MsvcDir
$MsvcBin = Join-Path $MsvcDir 'bin\Hostx64\x64'
$MsvcLib = Join-Path $MsvcDir 'lib\x64'
if (-not (Test-Path (Join-Path $MsvcBin 'link.exe'))) {
  throw "MSVC link.exe not found at $MsvcBin"
}

$KernelLib = Join-Path $SdkRoot 'c\um\x64\kernel32.lib'
if (-not (Test-Path $KernelLib)) {
  $index = Invoke-RestMethod 'https://api.nuget.org/v3-flatcontainer/microsoft.windows.sdk.buildtools/index.json'
  $versions = @($index.versions)
  $pick = $versions | Where-Object { $_ -like '10.0.26100.*' } | Select-Object -Last 1
  if (-not $pick) { $pick = $versions[-1] }
  $url = "https://api.nuget.org/v3-flatcontainer/microsoft.windows.sdk.buildtools/$pick/microsoft.windows.sdk.buildtools.$pick.nupkg"
  $nupkg = Join-Path $env:TEMP "sdk-buildtools-$pick.nupkg"
  Write-Host "Downloading Windows SDK BuildTools $pick"
  Invoke-WebRequest -Uri $url -OutFile $nupkg -UseBasicParsing
  if (Test-Path $SdkRoot) { Remove-Item $SdkRoot -Recurse -Force }
  New-Item -ItemType Directory -Path $SdkRoot | Out-Null
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  [System.IO.Compression.ZipFile]::ExtractToDirectory($nupkg, $SdkRoot)
}

if (-not (Test-Path $KernelLib)) { throw 'kernel32.lib missing after extraction.' }

$rc = Get-ChildItem (Join-Path $SdkRoot 'bin') -Recurse -Filter rc.exe |
  Where-Object { $_.FullName -match '\\x64\\' } |
  Sort-Object FullName -Descending |
  Select-Object -First 1
if (-not $rc) { throw 'rc.exe not found in the extracted SDK.' }

$env:RC = $rc.FullName
$env:LIB = "$MsvcLib;$SdkRoot\c\ucrt\x64;$SdkRoot\c\um\x64;$SdkRoot\c\winrt\x64"
$env:PATH = "$($rc.DirectoryName);$MsvcBin;$env:PATH"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = Join-Path $MsvcBin 'link.exe'

Write-Host "RC  = $env:RC"
Write-Host "LIB = $env:LIB"

Set-Location $Project
Write-Host 'Running cargo test...'
cargo test --manifest-path src-tauri\Cargo.toml
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host 'Building the Tauri release executable...'
bun scripts\tauri.mjs build --no-bundle
exit $LASTEXITCODE
