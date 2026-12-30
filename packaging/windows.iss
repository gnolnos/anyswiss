; Installs for the current person only, so it needs no administrator.
; iscc /DVersion=0.6.0 packaging\windows.iss
#ifndef Version
  #error Pass the version: /DVersion=x.y.z
#endif

[Setup]
AppId={{6E0B1B0C-52A4-4C8B-9E53-7C1D0C45A5A6}
AppName=C.A.S.A.K.
AppVersion={#Version}
AppPublisherURL=https://github.com/gnolnos/casak
DefaultDirName={autopf}\CASAK
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=casak-{#Version}-windows-x64-setup
SetupIconFile=casak.ico
UninstallDisplayIcon={app}\casak.ico
WizardStyle=modern
; Its window only hides when asked to close, so an update has to end a running copy.
CloseApplications=force
RestartApplications=no

[Files]
Source: "..\target\release\casak.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "casak.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-MIT"; DestDir: "{app}"
Source: "..\LICENSE-APACHE"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\C.A.S.A.K"; Filename: "{app}\casak.exe"; IconFilename: "{app}\casak.ico"

[Registry]
; The app itself adds this entry when the person turns on "start with Windows".
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "BaoTin"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\casak.exe"; Description: "{cm:LaunchProgram,C.A.S.A.K}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM casak.exe"; Flags: runhidden; RunOnceId: "EndCasak"
