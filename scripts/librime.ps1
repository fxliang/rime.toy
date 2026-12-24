# Shared by preparation, build, and test scripts. No persistent environment edits.
function Get-LibrimeDownloadUrl {
    param([string]$OfficialUrl, [string]$Proxy)
    $InCI = $env:GITHUB_ACTIONS -eq "true" -or ($env:CI -and $env:CI -ne "false")
    if ($InCI) {
        if ($Proxy) { throw "-Proxy is only supported for local downloads." }
        return $OfficialUrl
    }
    if (-not $Proxy) { $Proxy = $env:RIME_TOY_GITHUB_PROXY }
    if (-not $Proxy) { return $OfficialUrl }
    if ($Proxy -notmatch "^https?://") { throw "Proxy must be an HTTP(S) URL prefix." }
    return $Proxy.TrimEnd("/") + "/" + $OfficialUrl
}

function Get-LibrimeSettings {
    param([string]$Root, [string]$Target)
    if (-not $Target) {
        $RustInfo = & rustc.exe -vV
        if ($LASTEXITCODE -ne 0) { throw "rustc.exe -vV failed" }
        $Target = ($RustInfo | Where-Object { $_ -like "host: *" }) -replace "^host: ", ""
    }
    $Manifest = Get-Content (Join-Path $PSScriptRoot "librime-assets.json") -Raw | ConvertFrom-Json
    $Entry = $Manifest.architectures.PSObject.Properties |
        Where-Object { $_.Value.target -eq $Target }
    if (-not $Entry) {
        throw "Unsupported target '$Target'; expected i686-pc-windows-msvc, x86_64-pc-windows-msvc, or aarch64-pc-windows-msvc."
    }
    $Arch = $Entry.Name
    $Base = Join-Path $Root "third_party\librime\$($Manifest.version)\$Arch"
    [PSCustomObject]@{
        Target = $Target
        Arch = $Arch
        Version = $Manifest.version
        Download = $Manifest.download
        Machine = $Entry.Value.machine
        RuntimeHash = $Entry.Value.runtime
        DepsHash = $Entry.Value.deps
        Base = $Base
        Dist = Join-Path $Base "dist"
        Cache = Join-Path $Root ".cache\librime-$($Manifest.version)\$Arch"
    }
}

function Assert-LibrimeMachine {
    param([string]$Path, [int]$Expected)
    $Reader = [System.IO.BinaryReader]::new([System.IO.File]::OpenRead($Path))
    try {
        if ($Reader.ReadUInt16() -ne 0x5a4d) { throw "Invalid DLL: $Path" }
        $Reader.BaseStream.Position = 0x3c
        $Offset = $Reader.ReadUInt32()
        $Reader.BaseStream.Position = $Offset
        if ($Reader.ReadUInt32() -ne 0x4550) { throw "Invalid PE signature: $Path" }
        $Machine = $Reader.ReadUInt16()
        if ($Machine -ne $Expected) {
            throw ("Wrong DLL architecture: {0}; got 0x{1:X4}, expected 0x{2:X4}" -f $Path, $Machine, $Expected)
        }
    } finally {
        $Reader.Dispose()
    }
}

function Test-LibrimePrepared {
    param($Settings)
    foreach ($File in @("include\rime_api.h", "lib\rime.lib", "lib\rime.dll")) {
        if (-not (Test-Path (Join-Path $Settings.Dist $File) -PathType Leaf)) { return $false }
    }
    $Stamp = Join-Path $Settings.Base "prepared.json"
    if (-not (Test-Path $Stamp -PathType Leaf)) { return $false }
    $Saved = Get-Content $Stamp -Raw | ConvertFrom-Json
    if ($Saved.target -ne $Settings.Target -or $Saved.version -ne $Settings.Version -or
        $Saved.runtime -ne $Settings.RuntimeHash -or $Saved.deps -ne $Settings.DepsHash) {
        return $false
    }
    Assert-LibrimeMachine (Join-Path $Settings.Dist "lib\rime.dll") $Settings.Machine
    return $true
}

function Initialize-Librime {
    param($Settings)
    if (-not (Test-LibrimePrepared $Settings)) {
        & (Join-Path $PSScriptRoot "prepare-librime.ps1") -Target $Settings.Target
    }
    if (-not (Test-LibrimePrepared $Settings)) { throw "librime preparation incomplete" }
}
