param([Parameter(Mandatory)][string]$Python,[Parameter(Mandatory)][string]$OutputDir)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot -Parent
& $Python "$root/scripts/test-windows-peer-dtls.py"
if ($LASTEXITCODE -ne 0) { throw 'DTLS record tests failed' }
& $Python "$root/scripts/test-windows-peer-media.py"
if ($LASTEXITCODE -ne 0) { throw 'Studio RTC media tests failed' }
& $Python "$root/scripts/test-windows-encoder-slots.py"
if ($LASTEXITCODE -ne 0) { throw 'Studio mapped encoder frame test failed' }
$spec=Join-Path $OutputDir 'rtc-build'
New-Item -ItemType Directory -Force $spec | Out-Null
& $Python -m PyInstaller --noconfirm --clean --onedir --name producer-rtc --distpath "$spec/dist" --workpath "$spec/work" --specpath $spec --collect-all aioice --collect-all aiortc --collect-all av --collect-all pylibsrtp --collect-all _sounddevice_data "$root/crates/production-runtime/desktop/native/producer-rtc/windows_peer.py"
if ($LASTEXITCODE -ne 0) { throw 'Could not build the Windows media helper' }
$target=Join-Path $OutputDir rtc
New-Item -ItemType Directory -Force $target | Out-Null
Get-ChildItem -LiteralPath "$spec/dist/producer-rtc" | Copy-Item -Destination $target -Recurse -Force
