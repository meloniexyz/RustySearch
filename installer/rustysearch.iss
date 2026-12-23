; Builds the RustySearch installer. It installs for the current user, so it needs no administrator.
;   iscc /DSource=folder-with-rustysearch.exe /DVersion=0.1.0 installer\rustysearch.iss

#ifndef Source
  #define Source "..\dist\RustySearch"
#endif

[Setup]
; Never change this. Windows uses it to recognise an installed copy.
AppId={{6B0C7A52-3E0B-4C7E-9B0E-6E6B1B7C5A21}
AppName=RustySearch
AppVersion={#Version}
VersionInfoVersion={#Version}
AppPublisher=RustySearch
DefaultDirName={localappdata}\Programs\RustySearch
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=RustySearchSetup
SetupIconFile=..\assets\rustysearch.ico
UninstallDisplayIcon={app}\rustysearch.exe
UninstallDisplayName=RustySearch
Compression=lzma2/max
SolidCompression=yes
; The page below replaces the usual ones.
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
; The code below closes a running copy itself.
CloseApplications=no
WizardStyle=modern dark hidebevels includetitlebar
WizardBackImageFile=background.png
WizardImageFile=
WizardSmallImageFile=

[Messages]
SetupAppTitle=RustySearch
SetupWindowTitle=RustySearch

[InstallDelete]
; Libraries that a newer version no longer uses must not stay behind.
Type: filesandordirs; Name: "{app}\servo"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\RustySearch"; Filename: "{app}\rustysearch.exe"
Name: "{autodesktop}\RustySearch"; Filename: "{app}\rustysearch.exe"; Check: WantsDesktopIcon

[Run]
Filename: "{app}\rustysearch.exe"; Flags: nowait; Check: ShouldOpen

[Code]
const
  WM_CLOSE = $0010;
  RunningMutex = 'Local\RustySearch.Instance';

var
  DesktopIcon: TNewCheckBox;

function WantsDesktopIcon: Boolean;
begin
  Result := DesktopIcon.Checked;
end;

function ShouldOpen: Boolean;
begin
  Result := not WizardSilent;
end;

{ Asks a running copy to close, which also saves its tabs. }
function CloseBrowser: Boolean;
var
  Window: HWND;
  Attempt: Integer;
begin
  for Attempt := 1 to 60 do
  begin
    if not CheckForMutexes(RunningMutex) then
      break;
    Window := FindWindowByClassName('RustySearchWindow');
    if Window <> 0 then
      PostMessage(Window, WM_CLOSE, 0, 0);
    Sleep(250);
  end;
  Result := not CheckForMutexes(RunningMutex);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not CloseBrowser then
    Result := 'RustySearch is still open. Close it, then try again.';
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseBrowser;
  if not Result then
    SuppressibleMsgBox('RustySearch is still open. Close it, then try again.', mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usPostUninstall) and not UninstallSilent then
    if MsgBox('Also delete your bookmarks, settings and browsing data?', mbConfirmation,
      MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(ExpandConstant('{localappdata}\RustySearch'), True, True, True);
end;

procedure Center(Control: TControl; Top, Width: Integer);
begin
  Control.Width := Width;
  Control.Left := (WizardForm.ClientWidth - Width) div 2;
  Control.Top := Top;
end;

procedure InitializeWizard;
begin
  CreateCustomPage(wpWelcome, '', '');

  DesktopIcon := TNewCheckBox.Create(WizardForm);
  DesktopIcon.Parent := WizardForm;
  DesktopIcon.Caption := 'Add a desktop shortcut';
  DesktopIcon.Checked := True;
  DesktopIcon.Height := ScaleY(20);
  Center(DesktopIcon, WizardForm.ClientHeight * 355 div 432, ScaleX(160));
end;

{ The background already shows the logo and name, so only the controls that matter stay. }
procedure CurPageChanged(CurPageID: Integer);
var
  Failed: Boolean;
begin
  Failed := CurPageID = wpPreparing;
  WizardForm.MainPanel.Visible := False;
  WizardForm.BackButton.Visible := False;
  WizardForm.CancelButton.Visible := Failed;
  DesktopIcon.Visible := (CurPageID <> wpInstalling) and not Failed;
  WizardForm.InnerNotebook.Visible := (CurPageID = wpInstalling) or Failed;

  WizardForm.InnerNotebook.Left := 0;
  WizardForm.InnerNotebook.Width := WizardForm.ClientWidth;
  WizardForm.InnerNotebook.Top := WizardForm.ClientHeight * 270 div 432;
  WizardForm.InnerNotebook.Height := ScaleY(90);

  if CurPageID = wpInstalling then
  begin
    WizardForm.FilenameLabel.Visible := False;
    WizardForm.StatusLabel.Visible := False;
    Center(WizardForm.ProgressGauge, ScaleY(24), WizardForm.ClientWidth * 62 div 100);
    WizardForm.ProgressGauge.Height := ScaleY(8);
  end
  else if not Failed then
  begin
    WizardForm.NextButton.Caption := 'Install';
    WizardForm.NextButton.Font.Size := 11;
    WizardForm.NextButton.Height := ScaleY(40);
    Center(WizardForm.NextButton, WizardForm.ClientHeight * 292 div 432, ScaleX(180));
  end;
end;

procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  Confirm := CurPageID = wpInstalling;
end;
