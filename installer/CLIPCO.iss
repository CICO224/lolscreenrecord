; CLIPCO installer (Inno Setup 6). Built by tools/build.py.

#ifndef AppVersion
  #define AppVersion "1.1.0"
#endif
#define AppExe "CLIPCO.exe"

[Setup]
AppId={{3F7B2C1D-8E4A-4C6B-9D2E-5A1F0C7B8E93}
AppName=CLIPCO
AppVersion={#AppVersion}
AppVerName=CLIPCO {#AppVersion}
AppPublisher=CLIPCO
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
; Ask to close a running CLIPCO before installing/uninstalling.
AppMutex=ClipcoSingleInstance
CloseApplications=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "startup"; Description: "Start CLIPCO when I sign in (it waits in the tray until a game starts)"; GroupDescription: "Startup:"

[Files]
Source: "..\build\dist\CLIPCO\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{userprograms}\CLIPCO"; Filename: "{app}\{#AppExe}"; AppUserModelID: "Clipco.App"
Name: "{userdesktop}\CLIPCO"; Filename: "{app}\{#AppExe}"; AppUserModelID: "Clipco.App"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "CLIPCO"; ValueData: """{app}\{#AppExe}"" --background"; Tasks: startup; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "Open CLIPCO"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\CLIPCO\buffer"
