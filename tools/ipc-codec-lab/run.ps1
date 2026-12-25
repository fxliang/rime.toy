param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [int]$Iterations = 1000,
    [int]$MicroIterations = 500,
    [int]$Repetitions = 3,
    [string]$ServerExe = "",
    [switch]$SkipBuild
)
$ErrorActionPreference = "Stop"
$root = Split-Path (Split-Path $PSScriptRoot)
$manifest = Join-Path $PSScriptRoot "Cargo.toml"
$targetDir = Join-Path $root "target/ipc-codec-lab-windows"
$exe = Join-Path $targetDir "$Target/release/ipc-codec-lab.exe"
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$out = Join-Path $PSScriptRoot "results/$stamp-$Target"
New-Item -ItemType Directory -Path $out -Force | Out-Null
function Invoke-Lab([string[]]$Arguments, [string]$Destination) {
    $data = & $exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Experiment failed: $Arguments" }
    $null = ($data -join "`n") | ConvertFrom-Json
    [IO.File]::WriteAllText($Destination, ($data -join "`n"), [Text.UTF8Encoding]::new($false))
}
if (!$SkipBuild) {
    & cargo.exe test --locked --manifest-path $manifest --target-dir $targetDir --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Tests failed" }
    & cargo.exe build --release --locked --manifest-path $manifest --target-dir $targetDir --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Build failed" }
}
$metadata = [ordered]@{
    date = (Get-Date).ToString("o")
    target = $Target
    rustc = (& rustc.exe -Vv) -join "`n"
    os = [Environment]::OSVersion.VersionString
    cpu = @(Get-CimInstance Win32_Processor | Select-Object Name, NumberOfCores, NumberOfLogicalProcessors)
    logical_processors = [Environment]::ProcessorCount
    iterations = $Iterations
    micro_iterations = $MicroIterations
    repetitions = $Repetitions
    executable_sha256 = (Get-FileHash $exe -Algorithm SHA256).Hash
    lock_sha256 = (Get-FileHash (Join-Path $PSScriptRoot "Cargo.lock") -Algorithm SHA256).Hash
    server_exe = $ServerExe
    framing = "u32 LE byte count; capnp unpacked includes native segment header"
    micro_buffers = "fresh allocation; cached UTF-16; aligned read is measured separately"
}
if ($ServerExe) { $metadata.server_sha256 = (Get-FileHash $ServerExe -Algorithm SHA256).Hash }
[IO.File]::WriteAllText((Join-Path $out "environment.json"), ($metadata | ConvertTo-Json -Depth 5), [Text.UTF8Encoding]::new($false))
for ($round = 1; $round -le $Repetitions; $round++) {
    Write-Host "Round $round/$Repetitions"
    Invoke-Lab @("micro", "--iterations", "$MicroIterations") (Join-Path $out "micro-$round.json")
    # Alternate codec order to reduce a fixed warm-up/order bias.
    $codecs = if ($round % 2) { @("prost", "capnp") } else { @("capnp", "prost") }
    foreach ($codec in $codecs) {
        $modes = if ($codec -eq "prost") { @("utf8", "utf16-bytes", "utf16-units") } else { @("utf8", "utf16-units") }
        foreach ($mode in $modes) {
            foreach ($clients in @(1,32)) {
                foreach ($mixed in @($false,$true)) {
                  foreach ($direct in @($false,$true)) {
                    $arguments = @("pipe","--codec",$codec,"--text",$mode,"--clients","$clients","--iterations","$Iterations")
                    if ($mixed) { $arguments += "--mixed" }
                    if ($direct) { $arguments += "--direct" }
                    if ($ServerExe) { $arguments += @("--server-exe", $ServerExe) }
                    $file = "$codec-$mode-c$clients-mixed$mixed-direct$direct-r$round.json"
                    Invoke-Lab $arguments (Join-Path $out $file)
                  }
                }
            }
        }
    }
}
Write-Host "Raw results: $out"
