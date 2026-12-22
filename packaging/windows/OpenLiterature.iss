#define MyAppName "OpenLiterature"
#define MyAppVersion GetEnv("APP_VERSION")
#define MyAppPublisher "SaltGardenia"
#define MyAppExeName "openliterature.exe"

[Setup]
AppId={{6F2C1A7B-3D8E-4B51-9A0C-5E7D2F4A8C13}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\OpenLiterature
DefaultGroupName=OpenLiterature
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\..\dist
OutputBaseFilename=OpenLiterature-windows-x64-setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\{#MyAppExeName}
SetupIconFile=..\..\assets\branding\icon.ico
SetupLogging=yes

[Files]
Source: "..\..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\OpenLiterature"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\OpenLiterature"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "快捷方式："; Flags: unchecked

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "启动 OpenLiterature"; Flags: nowait postinstall skipifsilent
