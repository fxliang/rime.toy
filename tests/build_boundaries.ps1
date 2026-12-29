param([string]$Target = "x86_64-pc-windows-msvc", [string]$UiFeatures = "lua-ui")

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    # Inspect resolved normal/build dependencies, without dev-dependency unification.
    $HostGraph = & cargo.exe tree --color never --locked -p rime-toy --target $Target `
        --edges normal,build --prefix none --format "{p}"
    if ($LASTEXITCODE -ne 0) { throw "Host dependency graph failed." }
    $Unexpected = @($HostGraph -match "^(wasmi(?:_[a-z_]+)?|rime-toy-ui-core|rime-toy-ui-sdk|cpui|windows-bindgen|windows-rdl|mlua|mlua-sys|lua-src|luajit-src|webview2-com|webview2-com-sys|webview2-com-macros) v")
    if ($Unexpected.Count) {
        throw "Host includes UI runtime dependencies: $($Unexpected -join ', ')"
    }
    $UiGraph = & cargo.exe tree --color never --locked -p rime-toy-ui --target $Target `
        --no-default-features --features $UiFeatures `
        --edges normal,build --prefix none --format "{p}"
    if ($LASTEXITCODE -ne 0) { throw "UI dependency graph failed." }
    if ($UiGraph -match "^librime-sys v") { throw "UI includes the Rime engine." }
    if ($UiGraph -match "^cpui v") { throw "Candidate UI includes the settings toolkit." }
    $SettingsGraph = & cargo.exe tree --color never --locked -p rime-toy-settings --target $Target `
        --edges normal,build --prefix none --format "{p}"
    if ($LASTEXITCODE -ne 0) { throw "Settings dependency graph failed." }
    if ($SettingsGraph -match "^(librime-sys|rime-toy|rime-toy-ui) v") { throw "Settings depends on the host or candidate application." }
    if (-not ($SettingsGraph -match "^cpui v")) { throw "Settings toolkit missing." }
    if (-not ($SettingsGraph -match "^webview2-com v")) { throw "Settings Web preview runtime missing." }
    foreach ($Package in @("wasmi", "rime-toy-ui-sdk", "webview2-com")) {
        if (-not ($UiGraph -match ("^" + [regex]::Escape($Package) + " v"))) {
            throw "UI runtime is missing $Package."
        }
    }
    if ($UiFeatures -like "*lua-ui*" -and -not ($UiGraph -match "^mlua v")) {
        throw "UI Lua runtime is missing mlua."
    }
    Write-Host "Build boundaries verified: host excludes UI runtime/codegen; UI excludes librime ($Target)."
} finally {
    Pop-Location
}
