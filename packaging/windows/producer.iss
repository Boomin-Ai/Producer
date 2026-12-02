[Setup]
AppId={{C68BDBF3-1126-4D0B-A606-143D7AF9AABD}
AppName=Producer
AppPublisher=Boomin
AppPublisherURL=https://producer.dev
AppVersion={#StudioVersion}
VersionInfoVersion={#StudioVersion}.0
DefaultDirName={autopf}\Producer Studio
DefaultGroupName=Producer Studio
UninstallDisplayIcon={app}\producer-native-room.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline
OutputDir={#OutputFolder}
OutputBaseFilename=Producer_{#StudioVersion}_x64-setup
Compression=lzma2/fast
SolidCompression=yes
DisableProgramGroupPage=yes
WizardStyle=modern

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#Bootstrapper}"; DestDir: "{tmp}"; Flags: dontcopy

[Icons]
Name: "{group}\Producer Studio"; Filename: "{app}\producer-native-room.exe"; WorkingDir: "{app}"

[Code]
const
  WebViewKey = 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  CameraKey = 'SOFTWARE\Classes\CLSID\{FD88CA2B-8414-4137-966D-34152BE01AF6}\InprocServer32';

function HasRuntime(Root: Integer): Boolean;
var Version: String;
begin
  Result := RegQueryStringValue(Root, WebViewKey, 'pv', Version) and
    (Version <> '') and (Version <> '0.0.0.0');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var Code: Integer;
begin
  Result := '';
  if HasRuntime(HKLM32) or HasRuntime(HKCU32) then exit;
  ExtractTemporaryFile('MicrosoftEdgeWebview2Setup.exe');
  if not Exec(ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe'), '/silent /install',
      '', SW_HIDE, ewWaitUntilTerminated, Code) or
      not (HasRuntime(HKLM32) or HasRuntime(HKCU32)) then
    Result := 'Microsoft Edge WebView2 Runtime is required. Install the runtime and retry.';
end;

function CameraRoot(Is64: Boolean): Integer;
begin
  if Is64 then Result := HKLM64 else Result := HKLM32;
end;

function OwnsCamera(Is64: Boolean): Boolean;
var Server, Dll: String;
begin
  if Is64 then Dll := 'obs-virtualcam-module64.dll' else Dll := 'obs-virtualcam-module32.dll';
  Result := RegQueryStringValue(CameraRoot(Is64), CameraKey, '', Server) and
      (CompareText(RemoveQuotes(Server), ExpandConstant('{app}\virtual-camera\') + Dll) = 0);
end;

function NeedsCamera(Is64: Boolean): Boolean;
var Server: String;
begin
  Result := IsAdminInstallMode and
    (not RegQueryStringValue(CameraRoot(Is64), CameraKey, '', Server) or
     not FileExists(RemoveQuotes(Server)));
end;

[Run]
Filename: "{sys}\regsvr32.exe"; Parameters: "/s ""{app}\virtual-camera\obs-virtualcam-module64.dll"""; Flags: runhidden waituntilterminated; Check: NeedsCamera(True)
Filename: "{syswow64}\regsvr32.exe"; Parameters: "/s ""{app}\virtual-camera\obs-virtualcam-module32.dll"""; Flags: runhidden waituntilterminated; Check: NeedsCamera(False)

[UninstallRun]
Filename: "{sys}\regsvr32.exe"; Parameters: "/s /u ""{app}\virtual-camera\obs-virtualcam-module64.dll"""; Flags: runhidden waituntilterminated; Check: OwnsCamera(True); RunOnceId: ProducerCamera64
Filename: "{syswow64}\regsvr32.exe"; Parameters: "/s /u ""{app}\virtual-camera\obs-virtualcam-module32.dll"""; Flags: runhidden waituntilterminated; Check: OwnsCamera(False); RunOnceId: ProducerCamera32
