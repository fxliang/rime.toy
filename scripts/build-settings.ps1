param(
    [switch]$Release,
    [string]$Target,
    [string]$UiFeatures = "lua-ui"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    if (-not $Target) {
        $Target = (& rustc.exe -vV | Select-String "^host: ").ToString().Substring(6).Trim()
        if ($LASTEXITCODE -ne 0 -or -not $Target) { throw "Cannot determine Rust host target." }
    }
    $Features = "settings-ui"
    if ($UiFeatures) { $Features += ",$UiFeatures" }
    $Arguments = @("build", "--locked", "-p", "rime-toy-settings", "--no-default-features", "--features", $Features,
        "--bin", "rime-toy-settings", "--target", $Target, "--target-dir", (Join-Path $Root "target"))
    $Profile = "debug"
    if ($Release) { $Arguments += "--release"; $Profile = "release" }
    & cargo.exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Settings UI build failed." }
    $Output = Join-Path $Root "target\$Target\$Profile"
    Copy-Item (Join-Path $Output "rime-toy-settings.exe") (Join-Path $Output "rime.toy.settings.exe") -Force
    Write-Host "Settings: $(Join-Path $Output 'rime.toy.settings.exe')"
    Write-Host "Config/plugins are resolved beside the executable, or pass --config <path>."
} finally {
    Pop-Location
}
