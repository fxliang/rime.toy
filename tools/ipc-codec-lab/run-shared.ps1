param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [int]$Iterations = 1000,
    [int]$MicroIterations = 1000,
    [int]$Repetitions = 3,
    [string]$ServerExe = "",
    [switch]$SkipBuild
)
$ErrorActionPreference = "Stop"
$root = Split-Path (Split-Path $PSScriptRoot)
$targetDir = Join-Path $root "target/ipc-codec-lab-windows"
$manifest = Join-Path $PSScriptRoot "Cargo.toml"
$exe = Join-Path $targetDir "$Target/release/ipc-codec-lab.exe"
$out = Join-Path $PSScriptRoot ("results/shared-" + (Get-Date -Format "yyyyMMdd-HHmmss") + "-$Target")
New-Item -ItemType Directory -Path $out -Force | Out-Null
if (!$SkipBuild) {
    & cargo.exe test --locked --manifest-path $manifest --target-dir $targetDir --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Tests failed" }
    & cargo.exe build --release --locked --manifest-path $manifest --target-dir $targetDir --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Build failed" }
}
$environment = [ordered]@{
    experiment = "prost-shared"
    date = (Get-Date).ToString("o")
    target = $Target
    rustc = (& rustc.exe -Vv) -join "`n"
    os = [Environment]::OSVersion.VersionString
    cpu = @(Get-CimInstance Win32_Processor | Select-Object Name, NumberOfCores, NumberOfLogicalProcessors)
    iterations = $Iterations
    micro_iterations = $MicroIterations
    repetitions = $Repetitions
    executable_sha256 = (Get-FileHash $exe -Algorithm SHA256).Hash
    lock_sha256 = (Get-FileHash (Join-Path $PSScriptRoot "Cargo.lock") -Algorithm SHA256).Hash
    server_exe = $ServerExe
    buffers = "shared: Bytes fields, pooled receive BytesMut, reused UTF-16 scratch; baseline: fresh aligned receive"
}
if ($ServerExe) { $environment.server_sha256 = (Get-FileHash $ServerExe -Algorithm SHA256).Hash }
function Save-Result([string[]]$Arguments, [string]$File) {
    $data = & $exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Experiment failed: $Arguments" }
    $null = ($data -join "`n") | ConvertFrom-Json
    [IO.File]::WriteAllText((Join-Path $out $File), ($data -join "`n"), [Text.UTF8Encoding]::new($false))
}
[IO.File]::WriteAllText((Join-Path $out "environment.json"), ($environment | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
for ($round = 1; $round -le $Repetitions; $round++) {
    Write-Host "Shared experiment $round/$Repetitions"
    Save-Result @("shared-micro","--iterations","$MicroIterations") "micro-$round.json"
    $cases = @(
        @("prost","utf8","baseline"),
        @("prost","utf8","shared"),
        @("prost","utf16-bytes","baseline"),
        @("prost","utf16-bytes","shared"),
        @("capnp","utf16-units","baseline")
    )
    if ($round % 2 -eq 0) { [array]::Reverse($cases) }
    foreach ($case in $cases) {
        foreach ($clients in @(1,32)) {
            foreach ($mixed in @($false,$true)) {
                $arguments = @("pipe","--direct","--codec",$case[0],"--text",$case[1],"--clients","$clients","--iterations","$Iterations")
                if ($mixed) { $arguments += "--mixed" }
                if ($case[2] -eq "shared") { $arguments += "--shared" }
                if ($ServerExe) { $arguments += @("--server-exe", $ServerExe) }
                Save-Result $arguments "$($case[0])-$($case[1])-$($case[2])-c$clients-mixed$mixed-r$round.json"
            }
        }
    }
}
Write-Host "Raw results: $out"
