param([string]$Root = (Split-Path -Parent $PSScriptRoot))

$ErrorActionPreference = "Stop"
$ManifestPath = Join-Path $Root "licenses\inventory.json"
if (-not (Test-Path $ManifestPath)) {
    throw "Missing license inventory. Run scripts/update-third-party.py."
}
$Manifest = Get-Content $ManifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
if ($Manifest.format -ne 1) { throw "Unsupported license inventory format." }

function Get-LicenseInputHash {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Missing licensed input or notice: $Path"
    }
    $Bytes = [IO.File]::ReadAllBytes($Path)
    if ([IO.Path]::GetExtension($Path).ToLowerInvariant() -in @(
        ".toml", ".lock", ".json", ".yaml", ".md", ".txt"
    )) {
        $Text = [Text.Encoding]::UTF8.GetString($Bytes).Replace("`r`n", "`n")
        $Bytes = [Text.Encoding]::UTF8.GetBytes($Text)
    }
    $Hasher = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString($Hasher.ComputeHash($Bytes)).Replace("-", "").ToLowerInvariant()
    } finally {
        $Hasher.Dispose()
    }
}

foreach ($Collection in @($Manifest.inputs, $Manifest.files)) {
    if (-not $Collection -or -not @($Collection.PSObject.Properties).Count) {
        throw "License inventory must contain inputs and notice files."
    }
    foreach ($Entry in $Collection.PSObject.Properties) {
        $Actual = Get-LicenseInputHash (Join-Path $Root $Entry.Name)
        if ($Actual -ne $Entry.Value) {
            throw "License inventory is stale: $($Entry.Name). Review notices and run scripts/update-third-party.py."
        }
    }
}
# New files also need attribution review; checking only recorded hashes misses them.
$SharedRoot = (Join-Path $Root "shared").TrimEnd("\", "/")
$Expected = @($Manifest.inputs.PSObject.Properties.Name | Where-Object { $_ -like "shared/*" })
$Actual = @(Get-ChildItem $SharedRoot -Recurse -File | ForEach-Object {
    "shared/" + $_.FullName.Substring($SharedRoot.Length + 1).Replace("\", "/")
})
if (Compare-Object $Expected $Actual) {
    throw "Shared data inventory changed. Review attribution and run scripts/update-third-party.py."
}
Write-Host "Third-party license inventory verified."
