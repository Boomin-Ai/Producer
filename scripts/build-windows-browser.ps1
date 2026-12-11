param([Parameter(Mandatory)][string]$OutputDir,[string]$SdkDir)
$ErrorActionPreference='Stop'
$version='1.0.2903.40'
if (!$SdkDir) {
    $SdkDir=Join-Path $env:LOCALAPPDATA "Producer/build-cache/webview2-$version"
    if (!(Test-Path "$SdkDir/lib/net462/Microsoft.Web.WebView2.Core.dll")) {
        $zip=Join-Path $env:TEMP "producer-webview2-$version.zip"
        Invoke-WebRequest "https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/$version/microsoft.web.webview2.$version.nupkg" -OutFile $zip
        Expand-Archive -Force $zip $SdkDir
    }
}
$browser=Join-Path $OutputDir 'browser'
New-Item -ItemType Directory -Force $browser | Out-Null
$lib=Join-Path $SdkDir lib/net462
$source=Join-Path $PSScriptRoot '../crates/production-runtime/desktop/native'
$inputFile=(Resolve-Path "$source/windows-browser/StudioBrowser.cs").Path
$reviewForm=(Resolve-Path "$source/windows-browser/ReviewCollector.cs").Path
& "$env:WINDIR/Microsoft.NET/Framework64/v4.0.30319/csc.exe" /nologo /target:winexe /platform:x64 "/out:$browser/producer-browser.exe" /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.Web.Extensions.dll "/r:$lib/Microsoft.Web.WebView2.Core.dll" "/r:$lib/Microsoft.Web.WebView2.WinForms.dll" $inputFile $reviewForm
if ($LASTEXITCODE) {throw 'Studio Browser compile failed'}
Copy-Item "$lib/Microsoft.Web.WebView2.Core.dll","$lib/Microsoft.Web.WebView2.WinForms.dll","$SdkDir/runtimes/win-x64/native/WebView2Loader.dll","$source/monkey.js","$source/discord.js","$source/windows-browser/review-profile.js" $browser -Force
