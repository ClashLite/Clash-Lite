[Setup]
AppId=app.clashlite.desktop
AppName=Clash Lite
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Clash Lite
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\clashlite.exe
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no
WizardStyle=modern

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Clash Lite"; Filename: "{app}\clashlite.exe"; WorkingDir: "{app}"
