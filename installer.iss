#define MyAppName "ZetaCap Studio"
#define MyAppVersion "3.0.0"
#define MyAppPublisher "Fazzbro"
#define MyAppURL "https://github.com/Fazzbro/ZetaCap-Studio"
#define MyAppExeName "zetacap-studio-tauri.exe"

[Setup]
; Unique application GUID identifier for clean upgrades and uninstalls
AppId={{D37E8C2B-4A1B-4E82-95E0-0870F46E8B62}}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} v{#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
OutputDir=output
OutputBaseFilename=ZetaCap_Studio_v3.0.0_Setup
SetupIconFile=studio-ui\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "rust\target\release\zetacap-studio-tauri.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "presets\*"; DestDir: "{app}\presets"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "Poppins-Bold.ttf"; DestDir: "{app}"; Flags: ignoreversion
Source: "Poppins-Medium.ttf"; DestDir: "{app}"; Flags: ignoreversion
Source: "Helvetica-Bold.ttf"; DestDir: "{app}"; Flags: ignoreversion
Source: "Helvetica-Oblique.ttf"; DestDir: "{app}"; Flags: ignoreversion
Source: "SFPRODISPLAYMEDIUM.OTF"; DestDir: "{app}"; Flags: ignoreversion
Source: "Fraunces_72pt_Soft-BoldItalic.ttf"; DestDir: "{app}"; Flags: ignoreversion
Source: "mojangles.otf"; DestDir: "{app}"; Flags: ignoreversion
Source: "assets\brush_green.png"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "project\assets\luts\*"; DestDir: "{app}\project\assets\luts"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "project\assets\transition_landscape.mov"; DestDir: "{app}\project\assets"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
