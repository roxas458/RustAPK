[Setup]
AppId=RustAPK
AppName=RustAPK
AppVersion=0.1.0
DefaultDirName={localappdata}\Programs\RustAPK
DefaultGroupName=RustAPK
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
OutputDir=..\dist
OutputBaseFilename=RustAPK-0.1.0-Setup
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\rustapk.exe
[Files]
Source: "..\target\release\rustapk.exe"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{group}\RustAPK"; Filename: "{app}\rustapk.exe"
[Run]
Filename: "{app}\rustapk.exe"; Description: "Launch RustAPK"; Flags: nowait postinstall skipifsilent
