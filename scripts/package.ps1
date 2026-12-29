param(
    [Parameter(Mandatory = $true)][string]$Target,
    [string]$Version = "dev"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "librime.ps1")
$Settings = Get-LibrimeSettings -Root $Root -Target $Target
& (Join-Path $PSScriptRoot "check-licenses.ps1") -Root $Root
if ($Version -notmatch "^[A-Za-z0-9][A-Za-z0-9._-]*$") {
    throw "Version must be a safe archive name component."
}
$Release = Join-Path $Root "target\$Target\release"
$Output = Join-Path $Root "target\packages"
$Name = "rime.toy-$Version-windows-$($Settings.Arch)"
$Scratch = Join-Path $Output ("stage-" + [Guid]::NewGuid())
$Stage = Join-Path $Scratch $Name
$Archive = Join-Path $Output "$Name.zip"

try {
    New-Item -ItemType Directory -Force -Path $Stage | Out-Null
    foreach ($File in @("rime.toy.exe", "rime.toy.ui.exe", "rime.toy.settings.exe")) {
        $Source = Join-Path $Release $File
        Assert-LibrimeMachine $Source $Settings.Machine
        Copy-Item $Source $Stage
    }
    # Take runtime DLLs from the selected dependency, never from stale build output.
    if (-not (Test-LibrimePrepared $Settings)) { throw "Prepare librime for $Target first." }
    foreach ($Directory in @("bin", "lib")) {
        $Source = Join-Path $Settings.Dist $Directory
        if (Test-Path $Source) {
            Get-ChildItem $Source -Filter "*.dll" -File | ForEach-Object {
                Assert-LibrimeMachine $_.FullName $Settings.Machine
                Copy-Item $_.FullName $Stage -Force
            }
        }
    }
    if (-not (Test-Path (Join-Path $Stage "rime.dll"))) { throw "Package is missing rime.dll." }
    foreach ($File in @("rime.toy.toml", "rime.toy.ui.toml")) {
        Copy-Item (Join-Path $Root "$File.example") (Join-Path $Stage $File)
        Copy-Item (Join-Path $Root "$File.example") $Stage
    }
    foreach ($File in @("LICENSE.txt", "README.md", "THIRD-PARTY-NOTICES.md")) {
        Copy-Item (Join-Path $Root $File) $Stage
    }
    foreach ($Directory in @("shared", "docs", "licenses")) {
        Copy-Item (Join-Path $Root $Directory) $Stage -Recurse
    }
    # Package known generated examples, not arbitrary files in a running plugin directory.
    & (Join-Path $PSScriptRoot "build-wasm.ps1") -Release -UseExisting -Output $Stage
    foreach ($LuaPackage in @("example.lua", "abc.lua")) {
        $LuaDestination = Join-Path $Stage "backend\$LuaPackage"
        New-Item -ItemType Directory -Force -Path $LuaDestination | Out-Null
        foreach ($File in @("backend.toml", "backend.lua")) {
            Copy-Item (Join-Path $Root "examples\lua-backends\$LuaPackage\$File") $LuaDestination
        }
    }
    $WebDestination = Join-Path $Stage "backend\example.web"
    New-Item -ItemType Directory -Force -Path $WebDestination | Out-Null
    foreach ($File in @("backend.toml", "index.html", "style.css", "main.js", "rime-toy.js")) {
        Copy-Item (Join-Path $Root "examples\web-backends\example.web\$File") $WebDestination
    }
    # Rust's standard library has its own bundled dependency notices. Use the
    # actual build toolchain's document, rather than a snapshot of another release.
    $Sysroot = & rustc.exe --print sysroot
    if ($LASTEXITCODE -ne 0) { throw "rustc.exe --print sysroot failed." }
    $RuntimeCopyright = Join-Path $Sysroot "share\doc\rust\COPYRIGHT-library.html"
    if (-not (Test-Path $RuntimeCopyright)) {
        throw "Rust runtime notices are missing; install the rust-docs component for the build toolchain."
    }
    $RuntimeNotices = Join-Path $Stage "licenses\rust-runtime"
    New-Item -ItemType Directory -Force -Path $RuntimeNotices | Out-Null
    Copy-Item $RuntimeCopyright $RuntimeNotices
    $RustVersion = & rustc.exe -vV
    if ($LASTEXITCODE -ne 0) { throw "rustc.exe -vV failed." }
    $RustVersion | Set-Content (Join-Path $RuntimeNotices "toolchain.txt") -Encoding UTF8
    # Explicit staging keeps PDBs, build intermediates, logs and user data out.
    Compress-Archive -Path $Stage -DestinationPath $Archive -CompressionLevel Optimal -Force
    $Hash = (Get-FileHash -Algorithm SHA256 $Archive).Hash.ToLowerInvariant()
    "$Hash  $Name.zip" | Set-Content "$Archive.sha256" -Encoding ASCII
    Write-Host "Package: $Archive"
} finally {
    if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force }
}
