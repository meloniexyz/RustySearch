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
; RustySearch looks for this, so that it does not open while its files are being replaced.
SetupMutex=Local\RustySearch.Setup
DefaultDirName={localappdata}\Programs\RustySearch
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=RustySearchSetup
SetupIconFile=..\assets\icons\1-cat-face.ico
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

; scripts\build-installer.ps1 sets this when the installer will be signed.
#ifdef Uninstallers
SignedUninstaller=yes
SignedUninstallerDir={#Uninstallers}
#endif

[Messages]
SetupAppTitle=RustySearch
SetupWindowTitle=RustySearch

[InstallDelete]
; Files that a newer version no longer uses must not stay behind.
Type: filesandordirs; Name: "{app}\servo"
Type: filesandordirs; Name: "{app}\ublock"

[Files]
Source: "install.png"; Flags: dontcopy
Source: "track.png"; Flags: dontcopy
Source: "bar.png"; Flags: dontcopy
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\RustySearch"; Filename: "{app}\rustysearch.exe"
Name: "{autodesktop}\RustySearch"; Filename: "{app}\rustysearch.exe"; Check: WantsDesktopIcon

[Registry]
; Lets Windows offer RustySearch as the default browser. Only the user can make it that.
#define Capabilities "Software\Clients\StartMenuInternet\RustySearch\Capabilities"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "RustySearch"; ValueData: "{#Capabilities}"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\RustySearch"; ValueType: string; ValueData: "RustySearch"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\RustySearch\DefaultIcon"; ValueType: string; ValueData: "{app}\rustysearch.exe,0"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\RustySearch\shell\open\command"; ValueType: string; ValueData: """{app}\rustysearch.exe"""
Root: HKCU; Subkey: "{#Capabilities}"; ValueType: string; ValueName: "ApplicationName"; ValueData: "RustySearch"
Root: HKCU; Subkey: "{#Capabilities}"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\rustysearch.exe,0"
Root: HKCU; Subkey: "{#Capabilities}"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "A light web browser"
Root: HKCU; Subkey: "{#Capabilities}\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "RustySearchPage"
Root: HKCU; Subkey: "{#Capabilities}\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "RustySearchPage"
Root: HKCU; Subkey: "{#Capabilities}\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "RustySearchPage"
Root: HKCU; Subkey: "{#Capabilities}\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "RustySearchPage"
Root: HKCU; Subkey: "Software\Classes\RustySearchPage"; ValueType: string; ValueData: "Web page"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\RustySearchPage"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\RustySearchPage\DefaultIcon"; ValueType: string; ValueData: "{app}\rustysearch.exe,0"
Root: HKCU; Subkey: "Software\Classes\RustySearchPage\shell\open\command"; ValueType: string; ValueData: """{app}\rustysearch.exe"" ""%1"""

[Run]
Filename: "{app}\rustysearch.exe"; Parameters: "{code:OpenArguments}"; Flags: nowait; Check: ShouldOpen

[Code]
const
  WM_CLOSE = $0010;
  RunningMutex = 'Local\RustySearch.Instance';

var
  DesktopIcon: TNewCheckBox;
  InstallButton: TBitmapButton;
  Track, Bar: TBitmapImage;

function WantsDesktopIcon: Boolean;
begin
  Result := DesktopIcon.Checked;
end;

{ RustySearch leaves this file when somebody opens it during an update. }
function OpenRequest: String;
begin
  Result := GetEnv('RUSTYSEARCH_DATA');
  if Result = '' then
    Result := ExpandConstant('{localappdata}\RustySearch');
  Result := Result + '\update\open';
end;

function ShouldOpen: Boolean;
begin
  Result := not WizardSilent or (ExpandConstant('{param:OPEN|0}') = '1') or FileExists(OpenRequest);
end;

function InitializeSetup: Boolean;
begin
  DeleteFile(OpenRequest);
  Result := True;
end;

function OpenArguments(Param: String): String;
begin
  Result := '--installed';
  if ExpandConstant('{param:TABS|0}') = '1' then
    Result := Result + ' --tabs';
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

procedure InstallClicked(Sender: TObject);
begin
  WizardForm.NextButton.OnClick(WizardForm.NextButton);
end;

procedure LoadPicture(Image: TPngImage; Name: String);
begin
  ExtractTemporaryFile(Name);
  Image.LoadFromFile(ExpandConstant('{tmp}\' + Name));
end;

function NewBar(Picture: String; Width: Integer): TBitmapImage;
begin
  Result := TBitmapImage.Create(WizardForm);
  Result.Parent := WizardForm.InstallingPage;
  Result.Stretch := True;
  LoadPicture(Result.PngImage, Picture);
  Result.Height := ScaleY(6);
  Center(Result, ScaleY(30), Width);
end;

procedure InitializeWizard;
var
  BarWidth: Integer;
begin
  CreateCustomPage(wpWelcome, '', '');

  InstallButton := TBitmapButton.Create(WizardForm);
  InstallButton.Parent := WizardForm;
  InstallButton.Caption := 'Install';
  InstallButton.Stretch := True;
  LoadPicture(InstallButton.PngImage, 'install.png');
  InstallButton.Height := ScaleY(44);
  InstallButton.Cursor := crHand;
  InstallButton.OnClick := @InstallClicked;
  Center(InstallButton, WizardForm.ClientHeight * 282 div 432, ScaleX(200));

  DesktopIcon := TNewCheckBox.Create(WizardForm);
  DesktopIcon.Parent := WizardForm;
  DesktopIcon.Caption := 'Add a desktop shortcut';
  DesktopIcon.Checked := True;
  DesktopIcon.Height := ScaleY(20);
  Center(DesktopIcon, WizardForm.ClientHeight * 350 div 432, ScaleX(150));

  BarWidth := WizardForm.ClientWidth * 60 div 100;
  Track := NewBar('track.png', BarWidth);
  Bar := NewBar('bar.png', BarWidth);
  Bar.Width := 0;
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
var
  Filled: Int64;
begin
  if MaxProgress <= 0 then
    exit;
  Filled := Track.Width;
  Bar.Width := Filled * CurProgress div MaxProgress;
end;

{ The background already shows the logo and name, so only the controls that matter stay. }
procedure CurPageChanged(CurPageID: Integer);
var
  Installing, Failed: Boolean;
begin
  Installing := CurPageID = wpInstalling;
  Failed := CurPageID = wpPreparing;
  InstallButton.Visible := not Installing and not Failed;
  DesktopIcon.Visible := InstallButton.Visible;

  WizardForm.MainPanel.Visible := False;
  WizardForm.BackButton.Visible := False;
  WizardForm.CancelButton.Visible := Failed;
  { The Enter key still presses this one, so it is moved away instead of hidden. }
  WizardForm.NextButton.Left := -WizardForm.ClientWidth;

  WizardForm.InnerNotebook.Visible := Installing or Failed;
  WizardForm.InnerNotebook.Left := 0;
  WizardForm.InnerNotebook.Width := WizardForm.ClientWidth;
  WizardForm.InnerNotebook.Top := WizardForm.ClientHeight * 270 div 432;
  WizardForm.InnerNotebook.Height := ScaleY(90);
  WizardForm.FilenameLabel.Visible := False;
  WizardForm.StatusLabel.Visible := False;
  WizardForm.ProgressGauge.Visible := False;

  if InstallButton.Visible then
    WizardForm.ActiveControl := InstallButton;
end;

procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  Confirm := CurPageID = wpInstalling;
end;
