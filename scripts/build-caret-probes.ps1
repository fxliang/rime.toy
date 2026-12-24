param(
    [Parameter(Mandatory = $true)][string]$Output,
    [ValidateSet("x86", "x64", "arm64")][string]$HostArch = "x64"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot

function Find-CaretTools {
    # Match a complete toolset, including installations marked incomplete.
    # Do not depend on developer-machine paths or the current developer prompt.
    $Roots = @()
    if ($env:VCToolsInstallDir) { $Roots += $env:VCToolsInstallDir }
    $VsWhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $VsWhere) {
        $Installations = & $VsWhere -all -prerelease -products "*" -property installationPath
        if ($LASTEXITCODE -ne 0) { throw "vswhere.exe failed" }
        foreach ($Installation in $Installations) {
            $Tools = Join-Path $Installation "VC\Tools\MSVC"
            if (Test-Path $Tools) {
                $Roots += Get-ChildItem $Tools -Directory |
                    Sort-Object { [version]$_.Name } -Descending |
                    ForEach-Object { $_.FullName }
            }
        }
    }
    foreach ($ToolRoot in ($Roots | Select-Object -Unique)) {
        foreach ($ToolHost in (@($HostArch, "x64", "x86") | Select-Object -Unique)) {
            $X86 = Join-Path $ToolRoot "bin\Host$ToolHost\x86"
            $X64 = Join-Path $ToolRoot "bin\Host$ToolHost\x64"
            if ((Test-Path (Join-Path $X86 "ml.exe")) -and
                (Test-Path (Join-Path $X86 "link.exe")) -and
                (Test-Path (Join-Path $X64 "ml64.exe")) -and
                (Test-Path (Join-Path $X64 "link.exe"))) {
                return @{ x86 = $X86; x64 = $X64 }
            }
        }
    }
    throw "Caret probe assemblers not found; install the MSVC x64/x86 build tools (ml.exe, ml64.exe and link.exe)."
}

function Read-CaretSection {
    param([string]$Image, [int]$Machine, [int]$Length)
    $Bytes = [System.IO.File]::ReadAllBytes($Image)
    if ([BitConverter]::ToUInt16($Bytes, 0) -ne 0x5a4d) { throw "Invalid probe PE: $Image" }
    $Pe = [BitConverter]::ToUInt32($Bytes, 0x3c)
    if ([BitConverter]::ToUInt32($Bytes, $Pe) -ne 0x4550 -or
        [BitConverter]::ToUInt16($Bytes, $Pe + 4) -ne $Machine) {
        throw "Wrong probe PE signature/machine: $Image"
    }
    $Optional = $Pe + 24
    $Magic = [BitConverter]::ToUInt16($Bytes, $Optional)
    if ($Magic -eq 0x20b) { $Directories = $Optional + 112 }
    elseif ($Magic -eq 0x10b) { $Directories = $Optional + 96 }
    else { throw "Unknown probe optional header: $Image" }
    # A raw probe cannot use a PE import table or require base relocations.
    foreach ($Directory in @(1, 5)) {
        if ([BitConverter]::ToUInt32($Bytes, $Directories + 8 * $Directory) -ne 0 -or
            [BitConverter]::ToUInt32($Bytes, $Directories + 8 * $Directory + 4) -ne 0) {
            throw "Probe has imports or base relocations: $Image"
        }
    }
    $Sections = $Optional + [BitConverter]::ToUInt16($Bytes, $Pe + 20)
    $Count = [BitConverter]::ToUInt16($Bytes, $Pe + 6)
    $Result = $null
    for ($Index = 0; $Index -lt $Count; $Index++) {
        $Section = $Sections + 40 * $Index
        $Name = [System.Text.Encoding]::ASCII.GetString($Bytes, $Section, 8).TrimEnd([char]0)
        $Size = [BitConverter]::ToUInt32($Bytes, $Section + 8)
        # Linker-generated debug metadata (.rdata) is not part of the payload.
        # Exact .text hashing below also prevents new references to such data.
        if ($Size -eq 0 -or $Name -ne ".text") { continue }
        if ($null -ne $Result -or $Size -ne $Length) {
            throw "Unexpected probe section or length: $Name ($Size bytes)"
        }
        $RawSize = [BitConverter]::ToUInt32($Bytes, $Section + 16)
        $Offset = [BitConverter]::ToUInt32($Bytes, $Section + 20)
        if ($RawSize -lt $Size -or [uint64]$Offset + $Size -gt $Bytes.Length) {
            throw "Truncated probe section: $Image"
        }
        $Result = [byte[]]::new($Size)
        [Array]::Copy($Bytes, $Offset, $Result, 0, $Size)
    }
    if ($null -eq $Result) { throw "Probe has no .text section: $Image" }
    return ,$Result
}

$ToolDirs = Find-CaretTools
$Output = [System.IO.Path]::GetFullPath($Output)
New-Item -ItemType Directory -Force -Path $Output | Out-Null
foreach ($Probe in @(
    @{ Arch = "x86"; Assembler = "ml.exe"; Machine = 0x014c; Length = 1266; Bits = 32;
        Hash = "30777e599b8323eb17812dc90c4b2a279f3499bbb5b7f2755a818619ed2366bc" },
    @{ Arch = "x64"; Assembler = "ml64.exe"; Machine = 0x8664; Length = 1472; Bits = 64;
        Hash = "4ee4050c212c8c1fbb60fcf3023965f48b43e418361b8b1ad612dbbb5c1fcab7" }
)) {
    $Arch = $Probe.Arch
    $Source = Join-Path $Root "resource\caret-probe-$Arch.asm"
    $Object = Join-Path $Output "caret-probe-$Arch.obj"
    $Image = Join-Path $Output "caret-probe-$Arch.dll"
    $Binary = Join-Path $Output "caret-hook-$($Probe.Bits).bin"
    & (Join-Path $ToolDirs[$Arch] $Probe.Assembler) /nologo /c "/Fo$Object" $Source
    if ($LASTEXITCODE -ne 0) { throw "Caret assembler failed for $Arch" }
    $LinkArgs = @("/nologo", "/dll", "/noentry", "/fixed", "/nodefaultlib",
        "/incremental:no", "/opt:noref", "/opt:noicf", "/machine:$Arch", "/out:$Image", $Object)
    if ($Arch -eq "x86") { $LinkArgs += "/safeseh:no" }
    & (Join-Path $ToolDirs[$Arch] "link.exe") @LinkArgs
    if ($LASTEXITCODE -ne 0) { throw "Caret linker failed for $Arch" }
    $Payload = Read-CaretSection -Image $Image -Machine $Probe.Machine -Length $Probe.Length
    $Sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $Hash = ([BitConverter]::ToString($Sha.ComputeHash($Payload))).Replace("-", "").ToLowerInvariant()
    } finally { $Sha.Dispose() }
    if ($Hash -ne $Probe.Hash) { throw "Caret $Arch does not match original bytes: $Hash" }
    [System.IO.File]::WriteAllBytes($Binary, $Payload)
    Write-Host "Caret $Arch verified: $($Payload.Length) bytes, SHA-256 $Hash"
}
