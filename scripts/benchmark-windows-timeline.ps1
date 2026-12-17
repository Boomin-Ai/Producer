# Run on a detached Studio only. The test can create private preview files.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Studio,
    [Parameter(Mandatory)][string]$TestBinary,
    [Parameter(Mandatory)][string]$AppDirectory,
    [switch]$Incremental
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Studio).Path
$binary = (Resolve-Path -LiteralPath $TestBinary).Path
$app = (Resolve-Path -LiteralPath $AppDirectory).Path
foreach ($file in 'benchmark-only', 'Editorial/current.json') {
    if (!(Test-Path -LiteralPath (Join-Path $root $file) -PathType Leaf)) {
        throw "Use a detached timeline lab. Missing $file."
    }
}
$doc = Get-Content -Raw -LiteralPath (Join-Path $root 'Editorial/current.json') | ConvertFrom-Json
if (!($doc.edit.titles | Where-Object { $_.style.motion })) { throw 'Include a Producer Motion cue.' }
if (($doc.edit.clips | ForEach-Object { $_.start + $_.duration } | Measure-Object -Maximum).Maximum -gt 600) {
    throw 'Use a short timeline of up to 600 frames to exercise continuous playback.'
}
if ($Incremental) {
    $end = ($doc.edit.clips + $doc.edit.titles | ForEach-Object { $_.start + $_.duration } | Measure-Object -Maximum).Maximum
    if ($end -lt 180 -or $end -gt 15 * $doc.edit.fps) { throw 'Use 180 frames to 15 seconds for the playhead test.' }
    if (!($doc.edit.titles | Where-Object { $_.kind -eq 'caption' })) { throw 'Include a caption to test invalidation.' }
}
$vars = @{
    LIVE_TEST_FFMPEG = Join-Path $app 'ffmpeg.exe'
    PRODUCER_MOTION_HOST = Join-Path $app 'ProducerMotion'
    PRODUCER_MOTION_ROOT = Join-Path $root 'MotionCache'
    PRODUCER_WINDOWS_TIMELINE_LAB = $root
    PRODUCER_NATIVE_ROOM_HOME = $root
}
$old = @{}
try {
    foreach ($item in $vars.GetEnumerator()) {
        $old[$item.Key] = [Environment]::GetEnvironmentVariable($item.Key,'Process')
        [Environment]::SetEnvironmentVariable($item.Key,$item.Value,'Process')
    }
    $cases = @('windows_timeline_seek_benchmark','prepared_seek_preserves_exact_cut_and_clears_on_drop','packaged_motion_renders_both_orientations')
    if ($Incremental) {
        $cases = @('windows_incremental_motion','windows_motion_shape_equivalence') + $cases[1..2]
    }
    $tests = & $binary --ignored --list
    foreach ($case in $cases) {
        if (!($tests -match "::$case\b")) { throw "Test binary lacks $case" }
    }
    & $binary --ignored @cases --test-threads=1 --nocapture
    if ($LASTEXITCODE -ne 0) { throw "HD checks failed ($LASTEXITCODE)." }
} finally {
    foreach ($item in $old.GetEnumerator()) {
        [Environment]::SetEnvironmentVariable($item.Key,$item.Value,'Process')
    }
}
