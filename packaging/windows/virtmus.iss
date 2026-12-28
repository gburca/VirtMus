; Installer for Windows, made with Inno Setup:
;   iscc /DVersion=5.0.0 /DFiles=C:\folder\with\program /O. /FVirtMus-setup virtmus.iss
[Setup]
AppId={{7B0F3C52-5E0B-4B7C-9C1B-0D5C3E6B8A41}
AppName=VirtMus
AppVersion={#Version}
AppPublisher=Gabriel Burca
AppPublisherURL=http://virtmus.com/
DefaultDirName={autopf}\VirtMus
DefaultGroupName=VirtMus
DisableProgramGroupPage=yes
; Installs for one user without asking for an administrator, or for everybody.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=virtmus.ico
UninstallDisplayIcon={app}\virtmus.exe
LicenseFile=..\..\LICENSE.txt
WizardStyle=modern
SolidCompression=yes

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Files}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\VirtMus"; Filename: "{app}\virtmus.exe"
Name: "{autodesktop}\VirtMus"; Filename: "{app}\virtmus.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\virtmus.exe"; Description: "{cm:LaunchProgram,VirtMus}"; Flags: nowait postinstall skipifsilent
