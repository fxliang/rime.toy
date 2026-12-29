param(
    [Parameter(Mandatory = $true)][string]$Archive
)

# Inspect the actual release ZIP, without extracting or executing its contents.
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Archive = (Resolve-Path $Archive).Path
$Name = [IO.Path]::GetFileNameWithoutExtension($Archive)
$ExpectedHash = (Get-FileHash -Algorithm SHA256 $Archive).Hash.ToLowerInvariant()
$Sidecar = (Get-Content "$Archive.sha256" -Raw).Trim()
if ($Sidecar -ne "$ExpectedHash  $Name.zip") { throw "Incorrect package SHA256 sidecar." }

Add-Type -AssemblyName System.IO.Compression.FileSystem
$Zip = [IO.Compression.ZipFile]::OpenRead($Archive)
try {
    $Files = @{}
    foreach ($Entry in $Zip.Entries) {
        $Path = $Entry.FullName.Replace("\", "/")
        if (-not $Path.StartsWith("$Name/", [StringComparison]::Ordinal)) {
            throw "Unexpected archive root: $Path"
        }
        $Path = $Path.Substring($Name.Length + 1)
        if ($Path.Split("/") -contains "..") { throw "Invalid archive path: $Path" }
        if ($Path.EndsWith("/")) { continue }
        if ($Files.ContainsKey($Path)) { throw "Duplicate archive path: $Path" }
        if ($Path -match '(^|/)(usr|log|target|\.git|WebView2[^/]*)/|\.(pdb|log|tmp)$') {
            throw "Local data or build intermediates in package: $Path"
        }
        $Files[$Path] = $Entry
    }
    foreach ($Path in @(
        "rime.toy.exe", "rime.toy.ui.exe", "rime.toy.settings.exe", "rime.dll",
        "rime.toy.toml", "rime.toy.toml.example", "rime.toy.ui.toml", "rime.toy.ui.toml.example",
        "LICENSE.txt", "README.md", "THIRD-PARTY-NOTICES.md", "docs/web-backends.md",
        "licenses/native/webview2-sdk.txt", "licenses/rust-runtime/COPYRIGHT-library.html",
        "licenses/rust-runtime/toolchain.txt",
        "backend/example.lua/backend.toml", "backend/example.lua/backend.lua",
        "backend/abc.lua/backend.toml", "backend/abc.lua/backend.lua",
        "backend/example.horizontal/backend.toml", "backend/example.horizontal/ui.wasm",
        "backend/example.vertical/backend.toml", "backend/example.vertical/ui.wasm"
    )) {
        if (-not $Files.ContainsKey($Path) -or $Files[$Path].Length -eq 0) {
            throw "Missing or empty package file: $Path"
        }
    }
    # Check source bytes, not merely existence: stale output plugins and local
    # configurations must never replace the version being released.
    $Sources = @{
        "rime.toy.toml" = "rime.toy.toml.example"
        "rime.toy.ui.toml" = "rime.toy.ui.toml.example"
    }
    foreach ($File in @("backend.toml", "index.html", "style.css", "main.js", "rime-toy.js")) {
        $Sources["backend/example.web/$File"] = "examples/web-backends/example.web/$File"
    }
    foreach ($Path in $Sources.Keys) {
        if (-not $Files.ContainsKey($Path)) { throw "Missing package file: $Path" }
        $Stream = $Files[$Path].Open()
        $Hasher = [Security.Cryptography.SHA256]::Create()
        try {
            $Actual = [BitConverter]::ToString($Hasher.ComputeHash($Stream)).Replace("-", "")
        } finally { $Hasher.Dispose(); $Stream.Dispose() }
        $Expected = (Get-FileHash -Algorithm SHA256 (Join-Path $Root $Sources[$Path])).Hash
        if ($Actual -ne $Expected) { throw "Package differs from release source: $Path" }
    }
    Write-Host "Package contents verified: three applications, Lua/WASM/Web examples, source configs and notices ($Name)."
} finally {
    $Zip.Dispose()
}
