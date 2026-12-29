param(
    [string[]]$Targets = @("x86_64-pc-windows-msvc", "i686-pc-windows-msvc"),
    [switch]$UseExistingWasm
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$SavedPeer = $env:RIME_TEST_PEER_EXE
$SavedUi = $env:RIME_TEST_UI_EXE
Push-Location $Root
try {
    $Fixtures = @{}
    $HostFixtures = @{}
    foreach ($Target in $Targets) {
        & (Join-Path $PSScriptRoot "build-wasm.ps1") -Release -UseExisting:$UseExistingWasm -Output (Join-Path $Root "target\$Target\release")
        & cargo.exe build --locked -p rime-toy-ui --release --no-default-features --features lua-ui --bin rime-toy-ui --target $Target
        if ($LASTEXITCODE -ne 0) { throw "UI build failed: $Target" }
        $Messages = & cargo.exe test --locked -p rime-toy -p rime-toy-transport --no-default-features --features lua-ui --lib --target $Target --no-run --message-format=json
        if ($LASTEXITCODE -ne 0) { throw "Protocol fixture build failed: $Target" }
        $Artifacts = @($Messages | ForEach-Object {
            $Entry = $_ | ConvertFrom-Json
            if ($Entry.reason -eq "compiler-artifact" -and $Entry.executable -and $Entry.target.name -in @("rime_toy", "rime_toy_transport")) {
                $Entry
            }
        })
        if ($Artifacts.Count -ne 2) { throw "Expected host and transport library test executables: $Target" }
        $Fixtures[$Target] = ($Artifacts | Where-Object { $_.target.name -eq "rime_toy_transport" }).executable
        $HostFixtures[$Target] = ($Artifacts | Where-Object { $_.target.name -eq "rime_toy" }).executable
    }
    foreach ($Target in $Targets) {
        Remove-Item Env:RIME_TEST_PEER_EXE -ErrorAction SilentlyContinue
        Remove-Item Env:RIME_TEST_UI_EXE -ErrorAction SilentlyContinue
        $Fixture = $Fixtures[$Target]
        & $Fixture --nocapture --test-threads=1
        if ($LASTEXITCODE -ne 0) { throw "Protocol tests failed: $Target" }
        $env:RIME_TEST_UI_EXE = Join-Path $Root "target\$Target\release\rime-toy-ui.exe"
        & $HostFixtures[$Target] --exact host::ui_process::tests::standalone_ui_snapshot_reload_switch_and_shutdown --ignored --nocapture
        if ($LASTEXITCODE -ne 0) { throw "Standalone UI smoke failed: $Target" }
        foreach ($Peer in $Targets) {
            if ($Peer -eq $Target) { continue }
            $env:RIME_TEST_PEER_EXE = $Fixtures[$Peer]
            Remove-Item Env:RIME_TEST_UI_EXE -ErrorAction SilentlyContinue
            & $Fixture --exact named_pipe::tests::named_pipe_roundtrip_across_processes --nocapture
            if ($LASTEXITCODE -ne 0) { throw "Cross-architecture protocol test failed: $Target -> $Peer" }
        }
    }
} finally {
    $env:RIME_TEST_PEER_EXE = $SavedPeer
    $env:RIME_TEST_UI_EXE = $SavedUi
    Pop-Location
}
