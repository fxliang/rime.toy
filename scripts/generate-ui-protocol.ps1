$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
& cargo.exe run --locked --manifest-path (Join-Path $root "tools/ui-protocol-codegen/Cargo.toml") --target-dir (Join-Path $root "target/ui-protocol-codegen")
if ($LASTEXITCODE -ne 0) { throw "UI protocol generation failed" }
