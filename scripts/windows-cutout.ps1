# Pinned CPU inference runtime for Windows Cutout. No runtime network access.
# Dot-source, then call Sync-WindowsCutout <directory beside producer.exe>.
function Sync-WindowsCutout([string]$Destination) {
  $version = '1.23.2'
  $hash = '25fe172f7fcdf34f2b5b02c8b997f6b88abc282956849d4af4335af23d0c4e4a'
  $package = [IO.Path]::GetTempFileName()
  try {
    $url = "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/$version/microsoft.ml.onnxruntime.$version.nupkg"
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $package
    if ((Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash.ToLowerInvariant() -ne $hash) {
      throw 'Windows Cutout runtime checksum mismatch'
    }
    $licenses = Join-Path $Destination 'licenses\cutout'
    New-Item -ItemType Directory -Path $licenses -Force | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($package)
    try {
      foreach ($name in @('onnxruntime.dll','onnxruntime_providers_shared.dll')) {
        $entry = $archive.GetEntry("runtimes/win-x64/native/$name")
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $Destination $name), $true)
      }
      foreach ($name in @('LICENSE','ThirdPartyNotices.txt')) {
        $entry = $archive.GetEntry($name)
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $licenses "onnxruntime-$name"), $true)
      }
    } finally {
      $archive.Dispose()
    }
  } finally {
    Remove-Item -LiteralPath $package -Force
  }
  $model = Join-Path $PSScriptRoot '..\src-tauri\src\live\vendor\pphumanseg'
  Copy-Item -LiteralPath "$model\LICENSE" -Destination "$licenses\pphumanseg-LICENSE" -Force
  Copy-Item -LiteralPath "$model\README.md" -Destination "$licenses\pphumanseg-README.md" -Force
}
