param(
    [Parameter(Mandatory)][string]$StudioDir,
    [Parameter(Mandatory)][string]$RtcDir,
    [Parameter(Mandatory)][string]$WorkDir,
    [Parameter(Mandatory)][string]$OutputDir,
    [string]$Iscc,
    [switch]$PortableDev
)
$ErrorActionPreference = 'Stop'
if (!$PortableDev -and !$Iscc) { throw 'The Windows installer requires -Iscc.' }
$repo = Split-Path $PSScriptRoot -Parent
$WorkDir = [IO.Path]::GetFullPath($WorkDir)
$OutputDir = [IO.Path]::GetFullPath($OutputDir)
New-Item -ItemType Directory -Force $WorkDir,$OutputDir | Out-Null
$payload = Join-Path $WorkDir payload
New-Item -ItemType Directory $payload | Out-Null
function Get-VerifiedFile($Url, $Path, $Hash) {
    if (!(Test-Path -LiteralPath $Path)) { Invoke-WebRequest $Url -OutFile $Path }
    if ((Get-FileHash -LiteralPath $Path).Hash -ne $Hash) { throw "Incorrect SHA256 for $Path" }
}
Copy-Item -LiteralPath "$StudioDir/producer-native-room.exe","$StudioDir/browser",$RtcDir -Destination $payload -Recurse
$versionLine = Select-String -Path "$repo/crates/production-runtime/desktop/Cargo.toml" -Pattern '^version = "(\d+\.\d+\.\d+)"$'
$version = $versionLine.Matches[0].Groups[1].Value
$licenses = New-Item -ItemType Directory "$payload/licenses"
Copy-Item -LiteralPath "$repo/LICENSE" -Destination "$licenses/Producer.txt"

# Use the binaries themselves so a clean installation never depends on a package manager's PATH shim.
$zip = Join-Path $WorkDir 'ffmpeg-9.0.1-essentials_build.zip'
Get-VerifiedFile 'https://github.com/GyanD/codexffmpeg/releases/download/9.0.1/ffmpeg-9.0.1-essentials_build.zip' $zip 'fec81ae03971d9dd4be3ebe02e263bd2ec1d789483f931bdba5f5715e65da2e9'
Expand-Archive -LiteralPath $zip -DestinationPath "$WorkDir/ffmpeg" -Force
$ffmpegRoot = "$WorkDir/ffmpeg/ffmpeg-9.0.1-essentials_build"
Copy-Item -LiteralPath "$ffmpegRoot/bin/ffmpeg.exe","$ffmpegRoot/bin/ffprobe.exe" -Destination $payload
Copy-Item -LiteralPath "$ffmpegRoot/LICENSE" -Destination "$licenses/FFmpeg.txt"

# The published Producer DirectShow filters use their own camera CLSID.
$msi = Join-Path $WorkDir 'Producer_0.4.93_x64_en-US.msi'
Get-VerifiedFile 'https://github.com/Boomin-Ai/producer/releases/download/v0.4.93/Producer_0.4.93_x64_en-US.msi' $msi '5af000aa4be9de4e44f13cc6ddf7ecdd99ad4951997b7ac67b37607e46d6a58b'
$legacy = Join-Path $WorkDir legacy
$extract = Start-Process msiexec.exe -ArgumentList ('/a "{0}" /qn TARGETDIR="{1}"' -f $msi,$legacy) -WindowStyle Hidden -PassThru -Wait
if ($extract.ExitCode -ne 0) { throw "Legacy virtual camera extraction failed ($($extract.ExitCode))" }
$old = "$legacy/PFiles/Producer"
$driver = "$old/data/obs-plugins/win-dshow"
$receiver = New-Item -ItemType Directory "$payload/virtual-camera"
Copy-Item -LiteralPath "$driver/obs-virtualcam-module64.dll","$driver/obs-virtualcam-module32.dll","$driver/placeholder.png" -Destination $receiver
Copy-Item -LiteralPath "$old/licenses/COPYING" -Destination "$licenses/OBS.txt"

if ($PortableDev) {
    @'
@echo off
setlocal
set "PRODUCER_NATIVE_ROOM_HOME=%LOCALAPPDATA%\Producer Portable Shows Dev\Studio"
set "PRODUCER_DEV_OPEN_LOCAL_ROOM=1"
"%~dp0producer-native-room.exe" %*
'@ | Set-Content -LiteralPath "$payload/Start Producer Dev.cmd" -Encoding ascii
    $archive = Join-Path $OutputDir 'Producer-Portable-Shows-Dev-x64.zip'
    Compress-Archive -Path "$payload/*" -DestinationPath $archive
    $hash = (Get-FileHash $archive).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$archive.sha256", "$hash  Producer-Portable-Shows-Dev-x64.zip" + [char]10)
    return
}

$bootstrapper = Join-Path $WorkDir MicrosoftEdgeWebview2Setup.exe
Invoke-WebRequest 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $bootstrapper
$signature = Get-AuthenticodeSignature -LiteralPath $bootstrapper
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(?:^|, )O=Microsoft Corporation(?:,|$)') {
    throw 'Invalid Microsoft WebView2 bootstrapper signature'
}
& $Iscc /Qp "/DPayload=$payload" "/DBootstrapper=$bootstrapper" "/DOutputFolder=$OutputDir" "/DStudioVersion=$version" "$repo/packaging/windows/producer.iss"
if ($LASTEXITCODE) { throw "Installer compiler failed ($LASTEXITCODE)" }
$asset = Get-Item ("$OutputDir/Producer_{0}_x64-setup.exe" -f $version)
$hash = (Get-FileHash $asset.FullName).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$($asset.FullName).sha256", "$hash  $($asset.Name)" + [char]10)
