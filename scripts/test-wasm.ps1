param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [switch]$UseExistingWasm
)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Output = Join-Path $Root "target\$Target\release"
$SavedExamples = $env:RIME_TEST_WASM_DIR
Push-Location $Root
try {
    & (Join-Path $PSScriptRoot "build-wasm.ps1") -Release -UseExisting:$UseExistingWasm -Output $Output
    $env:RIME_TEST_WASM_DIR = Join-Path $Output "backend"
    & cargo.exe test --locked -p rime-toy-ui-core --no-default-features --features lua-ui --lib --target $Target -- `
        --exact shell::backend_host::tests::wasm_plugins_switch_render_click_reload_and_reject_faulty_modules `
        --ignored --nocapture
    if ($LASTEXITCODE -ne 0) { throw "WASM backend integration failed: $Target" }
} finally {
    $env:RIME_TEST_WASM_DIR = $SavedExamples
    Pop-Location
}
