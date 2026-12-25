param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [int]$Iterations = 10000,
    [int]$Repetitions = 3,
    [switch]$SkipBuild
)
$ErrorActionPreference = "Stop"
if ($Iterations -le 0 -or $Repetitions -le 0) { throw "Counts must be positive" }
$root = Split-Path (Split-Path $PSScriptRoot)
$targetDir = Join-Path $root "target/ipc-codec-lab-windows"
$manifest = Join-Path $PSScriptRoot "Cargo.toml"
$exe = Join-Path $targetDir "$Target/release/ipc-codec-lab.exe"
$out = Join-Path $PSScriptRoot ("results/fork-" + (Get-Date -Format "yyyyMMdd-HHmmss") + "-$Target")
New-Item -ItemType Directory -Path $out -Force | Out-Null
if (!$SkipBuild) {
    & cargo.exe test --locked --manifest-path $manifest --target-dir $targetDir --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Tests failed" }
    & cargo.exe build --release --locked --manifest-path $manifest --target-dir $targetDir --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Build failed" }
}
$environment = [ordered]@{
    experiment = "fork-schema-policy-micro"
    fork_commit = "2440edc84758e32261a100c136bcb209a550006b"
    date = (Get-Date).ToString("o")
    target = $Target
    rustc = (& rustc.exe -Vv) -join "`n"
    os = [Environment]::OSVersion.VersionString
    cpu = @(Get-CimInstance Win32_Processor | Select-Object Name, NumberOfCores, NumberOfLogicalProcessors)
    iterations = $Iterations
    repetitions = $Repetitions
    executable_sha256 = (Get-FileHash $exe -Algorithm SHA256).Hash
    lock_sha256 = (Get-FileHash (Join-Path $PSScriptRoot "Cargo.lock") -Algorithm SHA256).Hash
    boundary = "Pinned fork schema; synthetic memory copy, encoding and text consumption. No pipe, TSF, fork domain adapters or scheduling."
}
[IO.File]::WriteAllText((Join-Path $out "environment.json"), ($environment | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
for ($round = 1; $round -le $Repetitions; $round++) {
    Write-Host "Fork schema experiment $round/$Repetitions"
    $data = & $exe fork-micro --iterations $Iterations
    if ($LASTEXITCODE -ne 0) { throw "Experiment failed" }
    $null = ($data -join "`n") | ConvertFrom-Json
    [IO.File]::WriteAllText((Join-Path $out "micro-$round.json"), ($data -join "`n"), [Text.UTF8Encoding]::new($false))
}
Write-Host "Raw results: $out"
