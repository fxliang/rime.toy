$ErrorActionPreference = "Stop"
# Keep Cargo's long options and its literal "--" out of PowerShell's binder.
# In PowerShell-to-script calls, quote '--' (or pass it in a splatted array):
# ./scripts/test.ps1 -Target i686-pc-windows-msvc --all-targets '--' --test-threads=1
# An unquoted -- is consumed by PowerShell before this script receives $args.
$Target = $null
$NoRun = $false
$CargoArgs = @()
for ($Index = 0; $Index -lt $args.Count; $Index++) {
    $Argument = $args[$Index]
    if ($Argument -eq "--") {
        $CargoArgs += $args[$Index..($args.Count - 1)]
        break
    } elseif ($Argument -eq "-Target") {
        $Index++
        if ($Index -ge $args.Count) { throw "-Target requires a Rust target triple." }
        $Target = $args[$Index]
    } elseif ($Argument -eq "-NoRun") {
        $NoRun = $true
    } elseif ($Argument -eq "--target" -or $Argument -like "--target=*") {
        throw "Use the script's -Target parameter so librime matches the Cargo target."
    } else {
        $CargoArgs += $Argument
    }
}

$Root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "librime.ps1")
$SavedInclude = $env:LIBRIME_INCLUDE_DIR
$SavedLib = $env:LIBRIME_LIB_DIR
$SavedPath = $env:PATH
Push-Location $Root
try {
    $Settings = Get-LibrimeSettings -Root $Root -Target $Target
    Initialize-Librime $Settings
    $env:LIBRIME_INCLUDE_DIR = Join-Path $Settings.Dist "include"
    $env:LIBRIME_LIB_DIR = Join-Path $Settings.Dist "lib"
    $env:PATH = (Join-Path $Settings.Dist "lib") + ";" +
        (Join-Path $Settings.Dist "bin") + ";" + $SavedPath
    $Arguments = @("test", "--locked", "--target", $Settings.Target, "--target-dir", (Join-Path $Root "target"))
    # The root default member is the host. Test all native application/library
    # packages unless the caller explicitly chooses a Cargo package/workspace.
    $HasSelection = $false
    foreach ($Argument in $CargoArgs) {
        if ($Argument -eq "--") { break }
        if ($Argument -in @("-p", "--package", "--workspace") -or $Argument -like "--package=*") {
            $HasSelection = $true
        }
    }
    if (-not $HasSelection) {
        foreach ($Package in @("rime-toy", "rime-toy-ui", "rime-toy-settings",
            "rime-toy-ui-core", "rime-toy-protocol", "rime-toy-transport",
            "rime-toy-platform", "rime-toy-ui-graphics", "rime-toy-ui-sdk")) {
            $Arguments += @("-p", $Package)
        }
    }
    if ($NoRun) { $Arguments += "--no-run" }
    & cargo.exe @Arguments @CargoArgs
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    $env:LIBRIME_INCLUDE_DIR = $SavedInclude
    $env:LIBRIME_LIB_DIR = $SavedLib
    $env:PATH = $SavedPath
    Pop-Location
}

