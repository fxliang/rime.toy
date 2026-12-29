$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
. (Join-Path $Root "scripts\librime.ps1")
$SavedCI = $env:CI
$SavedActions = $env:GITHUB_ACTIONS
$SavedProxy = $env:RIME_TOY_GITHUB_PROXY
$Scratch = Join-Path ([System.IO.Path]::GetTempPath()) ("rime-build-check-" + [Guid]::NewGuid())

function Assert-Equal($Actual, $Expected) {
    if ($Actual -ne $Expected) { throw "Expected '$Expected', got '$Actual'" }
}

try {
    # Parse every fallback entry point even when CI builds through xtask.
    foreach ($Script in (Get-ChildItem (Join-Path $Root "scripts") -Filter "*.ps1" -File)) {
        $Tokens = $null
        $Errors = $null
        $null = [System.Management.Automation.Language.Parser]::ParseFile($Script.FullName, [ref]$Tokens, [ref]$Errors)
        if ($Errors.Count) { throw "PowerShell syntax errors in $($Script.Name): $Errors" }
    }
    # The Win32 frontend requires themed common controls on every target.
    # Validate the source input, not a developer machine's existing EXE.
    $Manifest = Join-Path $Root "apps\settings\resource\controls.manifest"
    $Xml = [xml](Get-Content $Manifest -Raw)
    $Controls = $Xml.assembly.dependency.dependentAssembly.assemblyIdentity
    Assert-Equal $Controls.name "Microsoft.Windows.Common-Controls"
    Assert-Equal $Controls.version "6.0.0.0"
    Assert-Equal $Controls.processorArchitecture "*"
    Assert-Equal $Controls.publicKeyToken "6595b64144ccf1df"
    $Url = "https://github.com/rime/librime/releases/download/1.19.0"
    $env:CI = $null
    $env:GITHUB_ACTIONS = $null
    $env:RIME_TOY_GITHUB_PROXY = $null
    Assert-Equal (Get-LibrimeDownloadUrl $Url) $Url
    $env:RIME_TOY_GITHUB_PROXY = "https://local.example/"
    Assert-Equal (Get-LibrimeDownloadUrl $Url) "https://local.example/$Url"
    foreach ($Mode in @("CI", "GITHUB_ACTIONS")) {
        $env:CI = $null
        $env:GITHUB_ACTIONS = $null
        [Environment]::SetEnvironmentVariable($Mode, "true", "Process")
        Assert-Equal (Get-LibrimeDownloadUrl $Url) $Url
        $Rejected = $false
        try { Get-LibrimeDownloadUrl $Url "https://local.example/" } catch {
            $Rejected = $_.Exception.Message -eq "-Proxy is only supported for local downloads."
        }
        if (-not $Rejected) { throw "CI accepted an explicit URL proxy" }
    }

    New-Item -ItemType Directory -Path $Scratch | Out-Null
    $Directories = @()
    foreach ($Target in @("i686-pc-windows-msvc", "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc")) {
        $Settings = Get-LibrimeSettings -Root $Root -Target $Target
        Assert-Equal $Settings.Target $Target
        Assert-Equal $Settings.Download $Url
        if ($Settings.DepsHash -notmatch "^[0-9a-f]{64}$" -or
            $Settings.RuntimeHash -notmatch "^[0-9a-f]{64}$") { throw "Invalid asset digest" }
        if ($Settings.Dist -in $Directories) { throw "Targets share a dependency directory" }
        $Directories += $Settings.Dist

        # Minimal PE headers test the machine check without executing a DLL.
        $Dll = Join-Path $Scratch "$($Settings.Arch).dll"
        $Writer = [System.IO.BinaryWriter]::new([System.IO.File]::Create($Dll))
        try {
            $Writer.Write([UInt16]0x5a4d)
            $Writer.BaseStream.Position = 0x3c
            $Writer.Write([UInt32]0x80)
            $Writer.BaseStream.Position = 0x80
            $Writer.Write([UInt32]0x4550)
            $Writer.Write([UInt16]$Settings.Machine)
        } finally { $Writer.Dispose() }
        Assert-LibrimeMachine $Dll $Settings.Machine
        $Rejected = $false
        try { Assert-LibrimeMachine $Dll 0 } catch { $Rejected = $true }
        if (-not $Rejected) { throw "Accepted the wrong DLL architecture" }
    }
    $Rejected = $false
    try { Get-LibrimeSettings -Root $Root -Target "armv7-pc-windows-msvc" } catch { $Rejected = $true }
    if (-not $Rejected) { throw "Accepted an unsupported target" }
    Write-Host "Build-script checks passed: common-controls manifest, official source, local-only proxy, target isolation, and DLL architecture."
} finally {
    $env:CI = $SavedCI
    $env:GITHUB_ACTIONS = $SavedActions
    $env:RIME_TOY_GITHUB_PROXY = $SavedProxy
    if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force }
}
