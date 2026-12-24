$ErrorActionPreference = "Stop"
$Checker = Join-Path (Split-Path -Parent $PSScriptRoot) "scripts\check-licenses.ps1"
$Fixture = Join-Path ([IO.Path]::GetTempPath()) ("rime-toy-license-test-" + [Guid]::NewGuid())
$Utf8 = New-Object Text.UTF8Encoding $false

function Write-FixtureText {
    param([string]$Name, [string]$Text)
    [IO.File]::WriteAllText((Join-Path $Fixture $Name), $Text, $Utf8)
}

function Get-FixtureTextHash {
    param([string]$Text)
    $Hasher = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString(
            $Hasher.ComputeHash($Utf8.GetBytes($Text))
        ).Replace("-", "").ToLowerInvariant()
    } finally {
        $Hasher.Dispose()
    }
}

function Assert-Rejected {
    param([string]$Reason)
    $Rejected = $false
    try { & $Checker -Root $Fixture } catch { $Rejected = $true }
    if (-not $Rejected) { throw "Expected license inventory rejection: $Reason" }
}

try {
    New-Item -ItemType Directory -Path (Join-Path $Fixture "licenses") -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $Fixture "shared") -Force | Out-Null
    $Data = "name: fixture`n"
    $Notice = "Fixture copyright and license`n"
    Write-FixtureText "shared\data.yaml" $Data
    Write-FixtureText "licenses\notice.txt" $Notice
    $Manifest = @{
        format = 1
        inputs = @{ "shared/data.yaml" = (Get-FixtureTextHash $Data) }
        files = @{ "licenses/notice.txt" = (Get-FixtureTextHash $Notice) }
    }
    Write-FixtureText "licenses\inventory.json" ($Manifest | ConvertTo-Json -Depth 4)
    & $Checker -Root $Fixture

    Write-FixtureText "shared\data.yaml" ($Data.Replace("`n", "`r`n"))
    & $Checker -Root $Fixture
    Write-FixtureText "shared\data.yaml" "changed data"
    Assert-Rejected "modified data"
    Write-FixtureText "shared\data.yaml" $Data

    Write-FixtureText "shared\extra.yaml" "unreviewed data"
    Assert-Rejected "new data"
    Remove-Item (Join-Path $Fixture "shared\extra.yaml")
    Write-FixtureText "licenses\notice.txt" "changed notice"
    Assert-Rejected "modified notice"
    Remove-Item (Join-Path $Fixture "licenses\notice.txt")
    Assert-Rejected "missing notice"
    Write-FixtureText "licenses\notice.txt" $Notice
    Remove-Item (Join-Path $Fixture "shared\data.yaml")
    Assert-Rejected "missing data"
    Write-Host "License inventory tests passed (valid, CRLF, changed/new/missing data and changed/missing notice)."
} finally {
    if (Test-Path $Fixture) { Remove-Item $Fixture -Recurse -Force }
}
