; Cicora installer (Inno Setup 6). Built by tools/build.py.
; The app was called CLIPCO until 1.18: the AppId, the mutex and the data folders keep that name, so
; updates install over it and nothing is lost; the old CLIPCO.exe, shortcuts and sign-in entry are removed.

#ifndef AppVersion
  #define AppVersion "1.1.0"
#endif
#ifndef AppNumVersion
  #define AppNumVersion AppVersion
#endif
#define AppExe "Cicora.exe"
#define RepoURL "https://github.com/CICO224/lolscreenrecord"

[Setup]
AppId={{3F7B2C1D-8E4A-4C6B-9D2E-5A1F0C7B8E93}
AppName=Cicora
AppVersion={#AppVersion}
AppVerName=Cicora {#AppVersion}
AppPublisher=Cicora
AppPublisherURL={#RepoURL}
AppSupportURL={#RepoURL}/issues
AppUpdatesURL={#RepoURL}/releases
AppCopyright=Copyright (c) 2026 Richson Limec. MIT License.
VersionInfoVersion={#AppNumVersion}
VersionInfoDescription=Cicora Setup
DefaultDirName={localappdata}\Programs\Cicora
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=Cicora-Setup-{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName=Cicora
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
WizardImageFile=wizard-large-164.bmp,wizard-large-328.bmp
WizardSmallImageFile=wizard-small-55.bmp,wizard-small-110.bmp
LicenseFile=..\LICENSE
ShowLanguageDialog=no
DisableWelcomePage=no
; Ask to close a running Cicora before installing/uninstalling.
AppMutex=ClipcoSingleInstance
CloseApplications=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
#ifdef SignTool
SignTool=clipco $f
SignedUninstaller=yes
#endif

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "startup"; Description: "Start Cicora when I sign in (recommended: it waits in the tray until a game starts)"; GroupDescription: "Startup:"

[Files]
Source: "..\build\dist\Cicora\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"

[Messages]
WelcomeLabel1=Welcome to Cicora
WelcomeLabel2=Cicora records your League of Legends games and finds the best moments for you: kills, teamfights, steals and outplays.%n%nIt waits quietly in the tray and only records while a match is live, using your graphics card so your game stays smooth.%n%nThis will install Cicora {#AppVersion} for your Windows account. No administrator rights are needed.
FinishedHeadingLabel=Cicora is ready
FinishedLabel=Play a match in Borderless or Windowed mode and Cicora takes care of the rest. Afterwards, open Matches to see the scoreboard and pick your highlights in the editor.

[Icons]
Name: "{userprograms}\Cicora"; Filename: "{app}\{#AppExe}"; AppUserModelID: "Clipco.App"
Name: "{userdesktop}\Cicora"; Filename: "{app}\{#AppExe}"; AppUserModelID: "Clipco.App"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Cicora"; ValueData: """{app}\{#AppExe}"" --background"; Tasks: startup; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "Open Cicora"; Flags: nowait postinstall skipifsilent
; Automatic updates (/UPDATE=1): bring Cicora back in the tray afterwards.
Filename: "{app}\{#AppExe}"; Parameters: "--background"; Flags: nowait; Check: IsUpdate

[InstallDelete]
; The app's old name (until 1.18)
Type: files; Name: "{app}\CLIPCO.exe"
Type: files; Name: "{userprograms}\CLIPCO.lnk"
Type: files; Name: "{userdesktop}\CLIPCO.lnk"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\CLIPCO\buffer"
Type: filesandordirs; Name: "{localappdata}\CLIPCO\voice"
Type: filesandordirs; Name: "{localappdata}\CLIPCO\vision"

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

function InitializeSetup: Boolean;
var
  i: Integer;
begin
  { During an automatic update Cicora closes itself; give it time to finish
    saving clips instead of asking the user to close it. }
  { Up to ~12 minutes: CLIPCO 1.9 and older could take 10 minutes to close
    after downloading an update. }
  if IsUpdate then
    for i := 1 to 1440 do
    begin
      if not CheckForMutexes('ClipcoSingleInstance') then Break;
      Sleep(500);
    end;
  Result := True;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  { The sign-in entry used to be called "CLIPCO" and run CLIPCO.exe: move it to Cicora. }
  if (CurStep = ssPostInstall) and RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CLIPCO') then
  begin
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CLIPCO');
    RegWriteStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Cicora',
      '"' + ExpandConstant('{app}\{#AppExe}') + '" --background');
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CLIPCO');
end;
