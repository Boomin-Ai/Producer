param(
    [ValidateSet('Check', 'Build', 'Test', 'Run')][string]$Action = 'Run',
    [string]$TargetDir = $env:CARGO_TARGET_DIR,
    # Optional Microsoft.Windows.SDK.CPP + .x64 NuGet extraction root.
    [string]$SdkNugetRoot = '',
    [string[]]$AppArgs = @(),
    [ValidateSet('debug', 'release')][string]$CargoProfile = 'debug',
    [switch]$CpuOnlyTests
)
$ErrorActionPreference = 'Stop'
$savedEnvironment = @{}
foreach ($name in @('PATH', 'LIB', 'INCLUDE', 'LIVE_TEST_FFMPEG', 'CARGO_TARGET_DIR')) {
    $savedEnvironment[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
$repo = Split-Path $PSScriptRoot -Parent
$desktopDir = Join-Path $repo 'crates\production-runtime\desktop'
if (-not $TargetDir) { $TargetDir = Join-Path $repo 'target-native-windows' }
$env:CARGO_TARGET_DIR = [IO.Path]::GetFullPath($TargetDir)

# Use the installed MSVC tools without changing the system PATH or defaults.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not (Test-Path $vswhere)) { throw 'Visual Studio C++ Build Tools are required.' }
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'MSVC x64 build tools were not found.' }
$vc = Get-ChildItem (Join-Path $vs 'VC\Tools\MSVC') -Directory | Sort-Object Name -Descending | Select-Object -First 1
$env:PATH = "$($vc.FullName)\bin\Hostx64\x64;$env:PATH"
$env:LIB = "$($vc.FullName)\lib\x64;$env:LIB"
$env:INCLUDE = "$($vc.FullName)\include;$env:INCLUDE"
if ($SdkNugetRoot) {
    $sdk = Join-Path $SdkNugetRoot 'microsoft.windows.sdk.cpp\c'
    $sdkLib = Join-Path $SdkNugetRoot 'microsoft.windows.sdk.cpp.x64\c'
    $version = Get-ChildItem "$sdk\Include" -Directory | Sort-Object Name -Descending | Select-Object -First 1
    if (-not $version -or -not (Test-Path "$sdkLib\um\x64\kernel32.lib")) { throw 'Incomplete NuGet Windows SDK.' }
    $env:PATH = "$sdk\bin\$($version.Name)\x64;$env:PATH"
    $env:LIB = "$sdkLib\um\x64;$sdkLib\ucrt\x64;$env:LIB"
    $env:INCLUDE = "$($version.FullName)\ucrt;$($version.FullName)\shared;$($version.FullName)\um;$env:INCLUDE"
} else {
    $sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10'
    $version = Get-ChildItem "$sdk\Include" -Directory | Sort-Object Name -Descending | Select-Object -First 1
    if (-not $version) { throw 'Install Windows SDK or pass -SdkNugetRoot.' }
    $env:PATH = "$sdk\bin\$($version.Name)\x64;$env:PATH"
    $env:LIB = "$sdk\Lib\$($version.Name)\um\x64;$sdk\Lib\$($version.Name)\ucrt\x64;$env:LIB"
    $env:INCLUDE = "$($version.FullName)\ucrt;$($version.FullName)\shared;$($version.FullName)\um;$env:INCLUDE"
}
Push-Location $desktopDir
try {
    $command = switch ($Action) { 'Test' { 'test' } 'Check' { 'check' } default { 'build' } }
    [string[]]$profileArgs = if ($CargoProfile -eq 'release') { @('--release') } else { @() }
    [string[]]$testArgs = @()
    if ($CpuOnlyTests) {
        if ($Action -ne 'Test') { throw '-CpuOnlyTests requires -Action Test.' }
        # The CPU runner has no DX12 adapter. Run these pixel comparisons
        # in the unfiltered suite on physical Windows before publication.
        $gpuTests = @(
            'posters::thumbnail_tests::output_graph_rasterizes_into_a_reduced_size_thumbnail'
            'engine::scene_mix::tests::continuous_mix_samples_both_moving_inputs_on_both_outputs'
            'global_cues::tests::authored_global_cue_first_frame_and_clear_on_both_outputs'
            'platform::tests::live_input_grade_changes_only_the_selected_source_pixels'
        )
        $testArgs = @('--')
        foreach ($gpuTest in $gpuTests) {
            Write-Warning "Requires a physical DX12 adapter: $gpuTest"
            $testArgs += @('--skip', $gpuTest)
        }
    }
    if ($Action -eq 'Test' -and !$env:LIVE_TEST_FFMPEG) {
        $env:LIVE_TEST_FFMPEG = (Get-Command ffmpeg.exe -ErrorAction Stop).Source
    }
    & cargo +1.99.1 $command @profileArgs --locked -j 4 @testArgs
    if ($LASTEXITCODE -ne 0) { throw "Producer desktop $command failed ($LASTEXITCODE)." }
    if ($Action -in 'Run','Build') {
        $motion = Join-Path $env:CARGO_TARGET_DIR "$CargoProfile/ProducerMotion"
        New-Item -ItemType Directory -Force $motion | Out-Null
        Copy-Item -LiteralPath "$repo/scripts/producer-motion/package.json","$repo/scripts/producer-motion/package-lock.json",(Get-Command node.exe).Source -Destination $motion -Force
        npm.cmd ci --prefix $motion --ignore-scripts --no-audit --no-fund
        if ($LASTEXITCODE) { throw 'Motion Canvas installation failed' }
        & (Join-Path $PSScriptRoot 'build-windows-browser.ps1') -OutputDir (Join-Path $env:CARGO_TARGET_DIR $CargoProfile) -SdkDir $env:PRODUCER_WEBVIEW2_SDK
    }
    if ($Action -eq 'Run') {
        & (Join-Path $env:CARGO_TARGET_DIR "$CargoProfile/producer-native-room.exe") @AppArgs
        if ($LASTEXITCODE -ne 0) { throw "Producer desktop exited with $LASTEXITCODE." }
    }
} finally {
    Pop-Location
    foreach ($name in $savedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($name, $savedEnvironment[$name], 'Process')
    }
}
