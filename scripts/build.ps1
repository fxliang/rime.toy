param(
    [switch]$Release,
    [string]$Target,
    [switch]$UseExistingWasm,
    [switch]$SkipWasm,
    [string]$UiFeatures = "lua-ui",
    [switch]$SettingsUi = $true
)

$ErrorActionPreference = "Stop"
if ($SkipWasm -and $UseExistingWasm) {
    throw "Choose either -SkipWasm or -UseExistingWasm."
}
$Root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "librime.ps1")
$SavedInclude = $env:LIBRIME_INCLUDE_DIR
$SavedLib = $env:LIBRIME_LIB_DIR
Push-Location $Root
try {
    $Settings = Get-LibrimeSettings -Root $Root -Target $Target
    Initialize-Librime $Settings
    $env:LIBRIME_INCLUDE_DIR = Join-Path $Settings.Dist "include"
    $env:LIBRIME_LIB_DIR = Join-Path $Settings.Dist "lib"
    $TargetArgs = @("--target", $Settings.Target, "--target-dir", (Join-Path $Root "target"))

    $Cargo = Get-Command cargo.exe -ErrorAction Stop
    $Arguments = @("build", "--locked", "-p", "rime-toy", "--bin", "rime-toy") + $TargetArgs
    $Profile = "debug"
    if ($Release) { $Arguments += "--release"; $Profile = "release" }
    & $Cargo.Source @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    $UiArguments = @("build", "--locked", "-p", "rime-toy-ui", "--no-default-features", "--bin", "rime-toy-ui") + $TargetArgs
    if ($UiFeatures) { $UiArguments += @("--features", $UiFeatures) }
    if ($Release) { $UiArguments += "--release" }
    & $Cargo.Source @UiArguments
    if ($LASTEXITCODE -ne 0) { throw "UI build failed" }
    if ($SettingsUi) {
        & (Join-Path $PSScriptRoot "build-settings.ps1") -Release:$Release -Target $Settings.Target -UiFeatures $UiFeatures
    }

    $Output = Join-Path $Root "target\$($Settings.Target)\$Profile"
    if ($SkipWasm) {
        Write-Host "WASM examples skipped; existing output plugins are preserved."
    } else {
        & (Join-Path $PSScriptRoot "build-wasm.ps1") -Release:$Release -UseExisting:$UseExistingWasm -Output $Output
    }
    foreach ($LuaPackage in @("example.lua", "abc.lua")) {
        $LuaBackend = Join-Path $Root "examples\lua-backends\$LuaPackage"
        if (Test-Path $LuaBackend) {
            $LuaDestination = Join-Path $Output "backend\$LuaPackage"
            New-Item -ItemType Directory -Force -Path $LuaDestination | Out-Null
            foreach ($File in @("backend.toml", "backend.lua")) {
                Copy-Item (Join-Path $LuaBackend $File) (Join-Path $LuaDestination $File) -Force
            }
        }
    }
    $WebDestination = Join-Path $Output "backend\example.web"
    New-Item -ItemType Directory -Force -Path $WebDestination | Out-Null
    foreach ($File in @("backend.toml", "index.html", "style.css", "main.js", "rime-toy.js")) {
        Copy-Item (Join-Path $Root "examples\web-backends\example.web\$File") (Join-Path $WebDestination $File) -Force
    }
    $ObsoleteRuneBackend = Join-Path $Output "backend\example.rune"
    if (Test-Path $ObsoleteRuneBackend) {
        Remove-Item $ObsoleteRuneBackend -Recurse -Force
    }
    Copy-Item (Join-Path $Output "rime-toy.exe") (Join-Path $Output "rime.toy.exe") -Force
    Copy-Item (Join-Path $Output "rime-toy-ui.exe") (Join-Path $Output "rime.toy.ui.exe") -Force
    foreach ($Directory in @("bin", "lib")) {
        $Source = Join-Path $Settings.Dist $Directory
        if (Test-Path $Source) {
            Get-ChildItem $Source -Filter "*.dll" -File | ForEach-Object {
                Copy-Item $_.FullName -Destination $Output -Force
            }
        }
    }
    Copy-Item -Path (Join-Path $Root "shared") -Destination (Join-Path $Output "shared") -Recurse -Force
    $Config = Join-Path $Output "rime.toy.toml"
    if (-not (Test-Path $Config)) {
        Copy-Item (Join-Path $Root "rime.toy.toml.example") $Config
    }
    $UiConfig = Join-Path $Output "rime.toy.ui.toml"
    if (-not (Test-Path $UiConfig)) {
        Copy-Item (Join-Path $Root "rime.toy.ui.toml.example") $UiConfig
    }
    Write-Host "Launch: $(Join-Path $Output 'rime.toy.exe')"
    Write-Host "UI config: $UiConfig (existing settings preserved; edit this file, not .example)"
} finally {
    $env:LIBRIME_INCLUDE_DIR = $SavedInclude
    $env:LIBRIME_LIB_DIR = $SavedLib
    Pop-Location
}

