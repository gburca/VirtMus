; Installer for Windows, made with Inno Setup:
;   iscc /DVersion=5.0 /DFiles=C:\folder\with\program /O. /FVirtMus-setup virtmus.iss
#define Numbers Copy(Version, 1, Pos("-", Version + "-") - 1)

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
VersionInfoVersion={#Numbers}
VersionInfoTextVersion={#Version}
VersionInfoProductTextVersion={#Version}
LicenseFile=..\..\LICENSE.txt
; The same as PrivacyPolicy.md in the wiki.
InfoBeforeFile=privacy.txt
WizardStyle=modern
SolidCompression=yes

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
; Only the first time. After that they are in the program's options.
Name: updates; Description: "Look for new versions on GitHub once a day"; GroupDescription: "Privacy:"; Check: IsFirstTime
Name: statistics; Description: "Ask me later whether to send usage statistics (if not, none are sent)"; GroupDescription: "Privacy:"; Check: IsFirstTime

[Files]
Source: "{#Files}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\VirtMus"; Filename: "{app}\virtmus.exe"
Name: "{autodesktop}\VirtMus"; Filename: "{app}\virtmus.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\virtmus.exe"; Description: "{cm:LaunchProgram,VirtMus}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\defaults.txt"

[Code]
function IsFirstTime: Boolean;
begin
  Result := not FileExists(ExpandConstant('{userappdata}\VirtMus\settings.txt'));
end;

{ The program reads this file before anyone's own settings. }
procedure CurStepChanged(Step: TSetupStep);
var
  Text: String;
begin
  if (Step = ssPostInstall) and IsFirstTime then begin
    if WizardIsTaskSelected('updates') then
      Text := 'check_updates=true'
    else
      Text := 'check_updates=false';
    if not WizardIsTaskSelected('statistics') then
      Text := Text + #13#10 + 'upload_stats=No';
    if not SaveStringToFile(ExpandConstant('{app}\defaults.txt'), Text + #13#10, False) then
      MsgBox('Your privacy choices could not be saved. Set them in Tools > Options.', mbError, MB_OK);
  end;
end;

{ The program knows which samples can go: not those that were changed, or that
  other songs and playlists use. If it was installed for everybody, this looks
  only at the music of whoever removes it. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Code: Integer;
  Virtmus: String;
begin
  Virtmus := ExpandConstant('{app}\virtmus.exe');
  if (Step = usUninstall) and not UninstallSilent
    and Exec(Virtmus, '--has-samples', '', SW_HIDE, ewWaitUntilTerminated, Code)
    and (Code = 0)
    and (MsgBox('Do you also want to delete the sample music?' + #13#10#13#10
      + 'Your own music is kept, and so are samples that you changed or use in '
      + 'your own songs and playlists.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES)
  then begin
    if not Exec(Virtmus, '--remove-samples', '', SW_HIDE, ewWaitUntilTerminated, Code)
      or (Code <> 0)
    then
      MsgBox('Some of the sample music could not be deleted.', mbError, MB_OK);
  end;
end;
