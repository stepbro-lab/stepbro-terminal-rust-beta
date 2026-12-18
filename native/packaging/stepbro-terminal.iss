#define AppVersion GetEnv("STEPBRO_VERSION")

[Setup]
AppId={{6B2E9F4D-8C1A-4E57-9B2D-5A7C3E1F0D84}
AppName=stepbro terminal beta
AppVersion={#AppVersion}
AppPublisher=stepbro lab
DefaultDirName={localappdata}\Programs\stepbro terminal beta
DefaultGroupName=stepbro terminal beta
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\target\release\installer
OutputBaseFilename=StepbroTerminal-{#AppVersion}-win-x64
SetupIconFile=icon.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\stepbro-terminal.exe

[Files]
Source: "..\target\release\stepbro-terminal.exe"; DestDir: "{app}"; Flags: ignoreversion
; A newer ConPTY than the one in Windows, which misplaces the cursor in full-screen programs.
Source: "..\target\release\conpty.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\OpenConsole.exe"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
Root: HKCU; Subkey: "Software\Classes\step"; ValueType: string; ValueName: ""; ValueData: "URL:stepbro terminal beta"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\step"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\step\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\stepbro-terminal.exe"" ""%1"""

[Icons]
Name: "{autoprograms}\stepbro terminal beta"; Filename: "{app}\stepbro-terminal.exe"
Name: "{autodesktop}\stepbro terminal beta"; Filename: "{app}\stepbro-terminal.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Run]
Filename: "{app}\stepbro-terminal.exe"; Description: "{cm:LaunchProgram,stepbro terminal beta}"; Flags: nowait postinstall skipifsilent
