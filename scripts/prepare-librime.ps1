param(
    [string]$Target,
    [string]$Proxy
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "librime.ps1")
$Settings = Get-LibrimeSettings -Root $Root -Target $Target

# CI always uses the official release. A URL prefix is an explicit local opt-in.
$DownloadBase = Get-LibrimeDownloadUrl -OfficialUrl $Settings.Download -Proxy $Proxy

$SevenZip = Get-Command 7z.exe -All -ErrorAction Stop |
    Where-Object { $_.Version -ge [Version]"24.0" } |
    Sort-Object Version -Descending |
    Select-Object -First 1
if (-not $SevenZip) {
    throw "7-Zip 24 or newer is required for the official ARM64 archive; add a current 7z.exe to PATH."
}
New-Item -ItemType Directory -Force -Path $Settings.Cache, $Settings.Base | Out-Null
$Assets = @(
    @{ Name = "rime-deps-$($Settings.Version)-Windows-msvc-$($Settings.Arch).7z"; Sha256 = $Settings.DepsHash; Stage = "deps" },
    @{ Name = "rime-$($Settings.Version)-Windows-msvc-$($Settings.Arch).7z"; Sha256 = $Settings.RuntimeHash; Stage = "runtime" }
)

foreach ($Asset in $Assets) {
    $Archive = Join-Path $Settings.Cache $Asset.Name
    if (-not (Test-Path $Archive)) {
        $Url = "$DownloadBase/$($Asset.Name)"
        $Partial = "$Archive.partial"
        try {
            Invoke-WebRequest -UseBasicParsing -TimeoutSec 120 -Uri $Url -OutFile $Partial
            $Hash = (Get-FileHash -Algorithm SHA256 $Partial).Hash.ToLowerInvariant()
            if ($Hash -ne $Asset.Sha256) { throw "SHA256 mismatch for $($Asset.Name): $Hash" }
            Move-Item $Partial $Archive -Force
        } finally {
            if (Test-Path $Partial) { Remove-Item $Partial -Force }
        }
    }
    $Hash = (Get-FileHash -Algorithm SHA256 $Archive).Hash.ToLowerInvariant()
    if ($Hash -ne $Asset.Sha256) { throw "SHA256 mismatch for $($Asset.Name): $Hash" }
    $ExtractTo = Join-Path $Settings.Cache $Asset.Stage
    New-Item -ItemType Directory -Force -Path $ExtractTo | Out-Null
    & $SevenZip.Source x -y $Archive "-o$ExtractTo" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Failed to unpack $($Asset.Name)" }
    # Dependency packages have include/lib/bin at their root; runtime uses dist/.
    $SourceRoot = if ($Asset.Stage -eq "runtime") { Join-Path $ExtractTo "dist" } else { $ExtractTo }
    foreach ($Directory in @("bin", "include", "lib")) {
        $Source = Join-Path $SourceRoot $Directory
        if (Test-Path $Source) {
            $Destination = Join-Path $Settings.Dist $Directory
            New-Item -ItemType Directory -Force -Path $Destination | Out-Null
            Copy-Item (Join-Path $Source "*") $Destination -Recurse -Force
        }
    }
}

foreach ($File in @("include\rime_api.h", "lib\rime.lib", "lib\rime.dll")) {
    if (-not (Test-Path (Join-Path $Settings.Dist $File) -PathType Leaf)) {
        throw "The librime release did not contain $File."
    }
}
Assert-LibrimeMachine (Join-Path $Settings.Dist "lib\rime.dll") $Settings.Machine
@{
    version = $Settings.Version
    target = $Settings.Target
    runtime = $Settings.RuntimeHash
    deps = $Settings.DepsHash
} | ConvertTo-Json | Set-Content (Join-Path $Settings.Base "prepared.json") -Encoding UTF8
Write-Host "Prepared official librime $($Settings.Version) for $($Settings.Target) at $($Settings.Dist)"
