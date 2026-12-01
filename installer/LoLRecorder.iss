; LoL Recorder installer (Inno Setup 6). Built by tools/build.py.

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#define AppExe "LoL Recorder.exe"

[Setup]
AppId={{6C1E6F7A-2B57-4E0B-9A0B-6D3C2E4F1A21}
AppName=LoL Recorder
AppVersion={#AppVersion}
AppVerName=LoL Recorder {#AppVersion}
AppPublisher=LoL Recorder
DefaultDirName={localappdata}\Programs\LoL Recorder
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=LoL-Recorder-Setup-{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName=LoL Recorder
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
; Ask to close a running LoL Recorder before installing/uninstalling.
AppMutex=LoLRecorderSingleInstance
CloseApplications=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "startup"; Description: "Start LoL Recorder when I sign in (it waits in the tray until a game starts)"; GroupDescription: "Startup:"

[Files]
Source: "..\build\dist\LoL Recorder\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{userprograms}\LoL Recorder"; Filename: "{app}\{#AppExe}"; AppUserModelID: "LoLRecorder.App"
Name: "{userdesktop}\LoL Recorder"; Filename: "{app}\{#AppExe}"; AppUserModelID: "LoLRecorder.App"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "LoL Recorder"; ValueData: """{app}\{#AppExe}"" --background"; Tasks: startup; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "Open LoL Recorder"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\LoL Recorder\buffer"
