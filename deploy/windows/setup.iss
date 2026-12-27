; The installer for Windows, made by app.ps1 with Inno Setup. It needs no administrator.
[Setup]
AppId=7Wonders-itsjacklau
AppName=7 Wonders
AppVersion={#Version}
AppPublisher=7 Wonders fan project
AppPublisherURL=https://github.com/itsjacklau/7-wonders
DefaultDirName={localappdata}\Programs\7 Wonders
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile={#Icon}
UninstallDisplayIcon={app}\7 Wonders.exe
UninstallDisplayName=7 Wonders
WizardStyle=modern
OutputDir=.
OutputBaseFilename=7-wonders-setup
Compression=lzma2/fast
CloseApplications=yes

[Files]
Source: "{#From}\*"; DestDir: "{app}"; Excludes: "*.cmd"; Flags: recursesubdirs ignoreversion

[InstallDelete]
Type: filesandordirs; Name: "{app}\web"

[Icons]
Name: "{autoprograms}\7 Wonders"; Filename: "{app}\7 Wonders.exe"
Name: "{autoprograms}\7 Wonders on Wi-Fi"; Filename: "{app}\7 Wonders.exe"; Parameters: "--lan"
Name: "{autodesktop}\7 Wonders"; Filename: "{app}\7 Wonders.exe"

[Run]
Filename: "{app}\7 Wonders.exe"; Description: "Play now"; Flags: nowait postinstall skipifsilent
