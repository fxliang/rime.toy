param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [switch]$NoRedirect,
    [switch]$StartupOnly,
    [switch]$AsyncLoading,
    [switch]$PaintRegression
)

# Keep the public smoke entry point on the same Win32 implementation.
$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'test-settings-native.ps1') @PSBoundParameters
