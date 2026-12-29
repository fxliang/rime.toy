param(
    [switch]$Release,
    [switch]$UseExisting,
    [string]$Output,
    [string]$Cargo = "cargo.exe"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Profile = "debug"
if ($Release) { $Profile = "release" }
Push-Location $Root
try {
    if (-not $UseExisting) {
        $Arguments = @("build", "--locked", "--target", "wasm32-unknown-unknown", "--target-dir", (Join-Path $Root "target"),
            "-p", "rime-toy-wasm-horizontal", "-p", "rime-toy-wasm-vertical")
        if ($Release) { $Arguments += "--release" }
        & $Cargo @Arguments
        if ($LASTEXITCODE -ne 0) {
            throw "WASM examples build failed; the selected toolchain requires wasm32-unknown-unknown."
        }
    }
    if ($Output) {
        foreach ($Name in @("horizontal", "vertical")) {
            $Source = Join-Path $Root "target\wasm32-unknown-unknown\$Profile\rime_toy_wasm_$Name.wasm"
            if (-not (Test-Path $Source -PathType Leaf)) {
                throw "Missing WASM example: $Source. -UseExisting requires artifacts for the selected profile ($Profile). Build them with wasm32-unknown-unknown, or use scripts/build.ps1 -SkipWasm for native/Lua builds."
            }
        }
        # Validate the complete pair before changing either destination package.
        foreach ($Name in @("horizontal", "vertical")) {
            $Source = Join-Path $Root "target\wasm32-unknown-unknown\$Profile\rime_toy_wasm_$Name.wasm"
            $Destination = Join-Path $Output "backend\example.$Name"
            New-Item -ItemType Directory -Force -Path $Destination | Out-Null
            Copy-Item $Source (Join-Path $Destination "ui.wasm") -Force
            Copy-Item (Join-Path $Root "examples\wasm-backends\$Name\backend.toml") (Join-Path $Destination "backend.toml") -Force
        }
        Write-Host "WASM examples: $(Join-Path $Output 'backend')"
    }
} finally {
    Pop-Location
}
