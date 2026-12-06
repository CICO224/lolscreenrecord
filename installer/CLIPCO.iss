; CLIPCO installer (Inno Setup 6). Built by tools/build.py.
; The app was called Cicora in 1.19: the AppId, the mutex and the data folders never changed, so updates
; install over it; its Cicora.exe, shortcuts and sign-in entry are replaced by CLIPCO's.

#ifndef AppVersion
  #define AppVersion "1.1.0"
#endif
#ifndef AppNumVersion
  #define AppNumVersion AppVersion
#endif
#define AppExe "CLIPCO.exe"
#define RepoURL "https://github.com/CICO224/lolscreenrecord"

[Setup]
AppId={{3F7B2C1D-8E4A-4C6B-9D2E-5A1F0C7B8E93}
AppName=CLIPCO
AppVersion={#AppVersion}
AppVerName=CLIPCO {#AppVersion}
AppPublisher=CLIPCO
AppPublisherURL={#RepoURL}
AppSupportURL={#RepoURL}/issues
AppUpdatesURL={#RepoURL}/releases
AppCopyright=Copyright (c) 2026 Richson Limec. PolyForm Noncommercial 1.0.0.
VersionInfoVersion={#AppNumVersion}
VersionInfoDescription=CLIPCO Setup
DefaultDirName={localappdata}\Programs\CLIPCO
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=CLIPCO-Setup-{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName=CLIPCO
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
WizardImageFile=wizard-large-164.bmp,wizard-large-328.bmp
WizardSmallImageFile=wizard-small-55.bmp,wizard-small-110.bmp
LicenseFile=..\LICENSE
ShowLanguageDialog=no
DisableWelcomePage=no
; Ask to close a running CLIPCO before installing/uninstalling.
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
Name: "startup"; Description: "Start CLIPCO when I sign in (recommended: it waits in the tray until a game starts)"; GroupDescription: "Startup:"

[Files]
#ifdef RustBuild
; The Rust + Tauri version (tools/build_rust.py): one CLIPCO.exe, FFmpeg, the songs and the icon.
Source: "..\build\rust\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion
#else
Source: "..\build\dist\CLIPCO\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion
#endif
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"

[Messages]
WelcomeLabel1=Welcome to CLIPCO
WelcomeLabel2=CLIPCO records your League of Legends games and finds the best moments for you: kills, teamfights, steals and outplays.%n%nIt waits quietly in the tray and only records while a match is live, using your graphics card so your game stays smooth.%n%nThis will install CLIPCO {#AppVersion} for your Windows account. No administrator rights are needed.
FinishedHeadingLabel=CLIPCO is ready
FinishedLabel=Play a match in Borderless or Windowed mode and CLIPCO takes care of the rest. Afterwards, open Matches to see the scoreboard and pick your highlights in the editor.

[Icons]
Name: "{userprograms}\CLIPCO"; Filename: "{app}\{#AppExe}"; AppUserModelID: "Clipco.App"
Name: "{userdesktop}\CLIPCO"; Filename: "{app}\{#AppExe}"; AppUserModelID: "Clipco.App"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "CLIPCO"; ValueData: """{app}\{#AppExe}"" --background"; Tasks: startup; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "Open CLIPCO"; Flags: nowait postinstall skipifsilent
; Automatic updates (/UPDATE=1): bring CLIPCO back in the tray afterwards.
Filename: "{app}\{#AppExe}"; Parameters: "--background"; Flags: nowait; Check: IsUpdate

[InstallDelete]
#ifdef RustBuild
; The Python version's files (the Rust version is one exe; settings and the library stay as they are)
Type: filesandordirs; Name: "{app}\_internal"
#endif
; What 1.19 (Cicora) installed
Type: files; Name: "{app}\Cicora.exe"
Type: files; Name: "{userprograms}\Cicora.lnk"
Type: files; Name: "{userdesktop}\Cicora.lnk"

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
  { During an automatic update CLIPCO closes itself; give it time to finish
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
  { In 1.19 the sign-in entry was called "Cicora" and ran Cicora.exe: move it to CLIPCO. }
  if (CurStep = ssPostInstall) and RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Cicora') then
  begin
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Cicora');
    RegWriteStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CLIPCO',
      '"' + ExpandConstant('{app}\{#AppExe}') + '" --background');
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Cicora');
end;
