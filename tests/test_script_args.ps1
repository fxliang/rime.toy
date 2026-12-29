$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Scratch = Join-Path ([IO.Path]::GetTempPath()) ("rime-test-args-" + [Guid]::NewGuid())
$SavedInclude = $env:LIBRIME_INCLUDE_DIR
$SavedLib = $env:LIBRIME_LIB_DIR
$SavedPath = $env:PATH
$SavedLocation = Get-Location
$SavedExitCode = $global:LASTEXITCODE

try {
    New-Item -ItemType Directory -Path (Join-Path $Scratch "scripts") -Force | Out-Null
    Copy-Item (Join-Path $Root "scripts\test.ps1") (Join-Path $Scratch "scripts\test.ps1")
    # Isolate argument forwarding from dependency downloads and actual builds.
    @'
function Get-LibrimeSettings {
    param($Root, $Target)
    @{ Target = $Target; Dist = $Root }
}
function Initialize-Librime { param($Settings) }
'@ | Set-Content (Join-Path $Scratch "scripts\librime.ps1")
    $Capture = @{ Arguments = @() }
    function cargo.exe {
        $Capture.Arguments = @($args)
        $global:LASTEXITCODE = 0
    }
    function Assert-CargoArgs {
        param([string[]]$Expected)
        $Packages = @()
        foreach ($Package in @("rime-toy", "rime-toy-ui", "rime-toy-settings",
            "rime-toy-ui-core", "rime-toy-protocol", "rime-toy-transport",
            "rime-toy-platform", "rime-toy-ui-graphics", "rime-toy-ui-sdk")) {
            $Packages += @("-p", $Package)
        }
        if ($Expected -notcontains "-p") {
            $Expected = $Expected[0..3] + $Packages + $Expected[4..($Expected.Count - 1)]
        }
        $Expected = $Expected[0..3] + @("--target-dir", (Join-Path $Scratch "target")) + $Expected[4..($Expected.Count - 1)]
        if (($Capture.Arguments | ConvertTo-Json -Compress) -ne
            ($Expected | ConvertTo-Json -Compress)) {
            throw "Incorrect Cargo arguments: $($Capture.Arguments | ConvertTo-Json -Compress)"
        }
        if ($env:LIBRIME_INCLUDE_DIR -ne $SavedInclude -or
            $env:LIBRIME_LIB_DIR -ne $SavedLib -or $env:PATH -ne $SavedPath -or
            (Get-Location).Path -ne $SavedLocation.Path) {
            throw "Test script did not restore the caller environment."
        }
    }
    $Runner = Join-Path $Scratch "scripts\test.ps1"
    & $Runner -Target i686-pc-windows-msvc --all-targets --quiet '--' --test-threads=1
    Assert-CargoArgs @("test", "--locked", "--target", "i686-pc-windows-msvc",
        "--all-targets", "--quiet", "--", "--test-threads=1")
    $Forwarded = @("-Target", "x86_64-pc-windows-msvc", "--lib", "--",
        "--test-threads=1", "a test filter")
    & $Runner @Forwarded
    Assert-CargoArgs @("test", "--locked", "--target", "x86_64-pc-windows-msvc",
        "--lib", "--", "--test-threads=1", "a test filter")
    & $Runner -Target aarch64-pc-windows-msvc -NoRun --all-targets --quiet
    Assert-CargoArgs @("test", "--locked", "--target", "aarch64-pc-windows-msvc",
        "--no-run", "--all-targets", "--quiet")
    & $Runner -Target x86_64-pc-windows-msvc -p rime-toy-transport --lib
    Assert-CargoArgs @("test", "--locked", "--target", "x86_64-pc-windows-msvc",
        "-p", "rime-toy-transport", "--lib")
    Copy-Item (Join-Path $Root "scripts\test-settings.ps1") (Join-Path $Scratch "scripts\test-settings.ps1")
    @'
param([string]$Executable, [switch]$NoRedirect, [switch]$StartupOnly, [switch]$AsyncLoading, [switch]$PaintRegression)
$Capture.Settings = @{} + $PSBoundParameters
'@ | Set-Content (Join-Path $Scratch "scripts\test-settings-native.ps1")
    foreach ($Case in @("Native", "StartupOnly", "AsyncLoading", "PaintRegression")) {
        $Arguments = @{ Executable = "a path with spaces\settings.exe"; NoRedirect = $true }
        if ($Case -ne "Native") { $Arguments[$Case] = $true }
        & (Join-Path $Scratch "scripts\test-settings.ps1") @Arguments
        if ($Capture.Settings.Count -ne $Arguments.Count) { throw "Settings wrapper changed argument count: $Case" }
        foreach ($Key in $Arguments.Keys) {
            if ($Capture.Settings[$Key] -ne $Arguments[$Key]) { throw "Settings wrapper did not forward $Key in $Case" }
        }
    }
    Write-Host "Test-script argument forwarding checks passed."
} finally {
    $env:LIBRIME_INCLUDE_DIR = $SavedInclude
    $env:LIBRIME_LIB_DIR = $SavedLib
    $env:PATH = $SavedPath
    $global:LASTEXITCODE = $SavedExitCode
    Set-Location $SavedLocation
    if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force }
}
