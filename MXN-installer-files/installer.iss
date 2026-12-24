[Setup]
AppName=MXN
AppVersion=1.0
DefaultDirName={localappdata}\Programs\MXN
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
DisableDirPage=yes
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\MXN.exe
OutputDir=out
OutputBaseFilename=MXN-Setup
CloseApplications=yes

[Files]
Source: "target\release\MXN.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "ublock\*"; DestDir: "{app}\extensions\ublock"; Flags: recursesubdirs ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\MXN"; Filename: "{app}\MXN.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\MXN"; Filename: "{app}\MXN.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\MXN.exe"; Description: "Open MXN"; Flags: nowait postinstall skipifsilent
