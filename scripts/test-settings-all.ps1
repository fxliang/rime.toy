param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [switch]$WebPreview
)

# Desktop interaction must be serialized. Each child gets its own isolated config.
$ErrorActionPreference = "Stop"
$Executable = (Resolve-Path $Executable).Path
$Root = Split-Path -Parent $PSScriptRoot
$Output = Join-Path $Root ("target\settings-suite-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $Output | Out-Null
$Results = @()
$Cases = @("Default", "Native", "Scroll", "ScrollOverlap", "Legacy", "Previews",
    "PreviewLayout", "PageWheel", "WheelPosition", "Lifecycle", "PluginPaint",
    "FixedWindow", "PreviewBackground", "TransparentPreview", "ConfigTemplate")
if ($WebPreview) { $Cases += "WebPreview" }
foreach ($Case in $Cases) {
    Write-Host "Settings smoke: $Case"
    $Arguments = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
        (Join-Path $PSScriptRoot "test-settings.ps1"), "-Executable", $Executable)
    if ($Case -eq "ConfigTemplate") {
        $Arguments += @("-ConfigTemplate", (Join-Path $Root "rime.toy.ui.toml.example"), "-FixedWindow")
    } elseif ($Case -eq "ScrollOverlap") {
        $Arguments += @("-Scroll", "-Overlap")
    } elseif ($Case -ne "Default") {
        $Arguments += "-$Case"
    }
    $Log = Join-Path $Output "$Case.log"
    $ErrorActionPreference = "Continue"
    try {
        $Lines = & powershell.exe @Arguments 2>&1 | ForEach-Object { $_.ToString() }
        $Code = $LASTEXITCODE
        $Lines | Set-Content $Log -Encoding UTF8
    } finally {
        $ErrorActionPreference = "Stop"
    }
    $Results += [pscustomobject]@{ Case = $Case; ExitCode = $Code; Log = $Log }
    Write-Host "$Case : exit $Code ($Log)"
    $Results | ConvertTo-Json | Set-Content (Join-Path $Output "results.json") -Encoding UTF8
}
$Results | Format-Table -AutoSize
Write-Host "Suite artifacts: $Output"
if (@($Results | Where-Object { $_.ExitCode -ne 0 }).Count) { exit 1 }
