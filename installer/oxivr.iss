; The installer and the uninstaller of OxiVR, for one user and never elevated. ci/installer.ps1
; builds it.
;   /DPackage  folder with the files for players
;   /DVersion  version of OxiVR

#if Ver < 0x06070000
  #error Inno Setup 6.7 or newer is needed
#endif

[Setup]
; Never change it: Windows and later versions of this installer know OxiVR by it.
AppId={{35F07F66-3D3A-4633-A9EB-A02CDFD9B578}
AppName=OxiVR
AppVersion={#Version}
AppPublisher=ThePhaseless
AppPublisherURL=https://github.com/ThePhaseless/OxiVR
PrivilegesRequired=lowest
; Windows 11
MinVersion=10.0.22000
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={autopf}\OxiVR
; One page with the folder and one button, then the progress, then the window of OxiVR.
DisableDirPage=no
DisableReadyPage=yes
DisableProgramGroupPage=yes
DisableFinishedPage=yes
DirExistsWarning=no
AllowCancelDuringInstall=no
; IsFree asks the player instead. Nothing is closed by force.
CloseApplications=no
SetupMutex=OxiVR-Setup
; It refuses folders behind junctions that the player has made, such as games moved to another disk.
; It protects elevated installers, and this one is never elevated.
RedirectionGuard=no
UsePreviousLanguage=no
WizardStyle=modern dynamic windows11 hidebevels
WizardSizePercent=100
SetupIconFile=..\crates\oxivr-app\oxivr.ico
WizardSmallImageFile=oxivr.png
; Without it, Inno Setup shows its own picture in the dark theme.
WizardSmallImageFileDynamicDark=oxivr.png
UninstallDisplayName=OxiVR
UninstallDisplayIcon={app}\oxivr.exe
Compression=lzma2/max
SolidCompression=yes
OutputBaseFilename=OxiVR-Setup
ShowLanguageDialog=no

[Languages]
; The first one is for every other language of Windows.
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"

[Messages]
; The title bar of every window and box.
SetupWindowTitle=OxiVR
SetupAppTitle=OxiVR
UninstallAppTitle=OxiVR
UninstallAppFullTitle=OxiVR
ErrorTitle=OxiVR
en.WizardSelectDir=Install OxiVR?
pl.WizardSelectDir=Zainstalować OxiVR?
en.SelectDirDesc=Version {#Version}%nThePhaseless
pl.SelectDirDesc=Wersja {#Version}%nThePhaseless
en.ButtonWizardBrowse=C&hange…
pl.ButtonWizardBrowse=Z&mień…
en.ButtonNext=&Install
pl.ButtonNext=&Zainstaluj
en.WizardInstalling=Installing OxiVR
pl.WizardInstalling=Instalowanie OxiVR
en.WizardUninstalling=Uninstalling OxiVR
pl.WizardUninstalling=Odinstalowywanie OxiVR
en.WinVersionTooLowError=OxiVR needs 64-bit Windows 11.
pl.WinVersionTooLowError=OxiVR wymaga 64-bitowego Windows 11.
en.OnlyOnTheseArchitectures=OxiVR needs 64-bit Windows 11.
pl.OnlyOnTheseArchitectures=OxiVR wymaga 64-bitowego Windows 11.
en.ConfirmUninstall=Uninstall OxiVR? Your games stay on the computer.
pl.ConfirmUninstall=Odinstalować OxiVR? Gry zostaną na komputerze.
en.UninstalledAll=OxiVR is uninstalled.
pl.UninstalledAll=OxiVR odinstalowane.
en.UninstalledMost=OxiVR is uninstalled. Some files are left.
pl.UninstalledMost=OxiVR odinstalowane. Część plików została.

[CustomMessages]
en.Elevated=Start it without administrator rights.
pl.Elevated=Uruchom bez uprawnień administratora.
en.Update=Update OxiVR?
pl.Update=Zaktualizować OxiVR?
en.UpdateButton=&Update
pl.UpdateButton=&Zaktualizuj
en.Again=Reinstall OxiVR?
pl.Again=Zainstalować OxiVR ponownie?
en.Older=Install an older version?
pl.Older=Zainstalować starszą wersję?
en.FromTo=From version %1 to %2%nThePhaseless
pl.FromTo=Z wersji %1 do %2%nThePhaseless
en.NoAccess=Choose another folder. You cannot write to this one.
pl.NoAccess=Wybierz inny folder. W tym nie można zapisywać.
en.NoAccessInstalled=You cannot write to the folder of OxiVR.
pl.NoAccessInstalled=Nie można zapisywać w folderze OxiVR.
en.InUse=Close OxiVR and your games
pl.InUse=Zamknij OxiVR i gry
en.InUseSetup=Setup cannot replace files that are in use.
pl.InUseSetup=Instalator nie może podmienić plików, które są w użyciu.
en.InUseUninstall=Uninstall cannot remove files that are in use.
pl.InUseUninstall=Dezinstalator nie może usunąć plików, które są w użyciu.
en.KeepData=Keep your OxiVR settings?
pl.KeepData=Zachować ustawienia OxiVR?
en.KeepDataText=Your added games, their names and the chosen runtimes will be useful if you install it again.
pl.KeepDataText=Dodane gry, ich nazwy i wybrane środowiska przydadzą się po ponownej instalacji.
en.Keep=&Keep
pl.Keep=&Zachowaj
en.Delete=&Delete
pl.Delete=&Usuń

[Files]
; Setup leaves a file that only an older version had. A version that drops a file names it in a line
; of its own in [InstallDelete], never with a pattern: that would take away the uninstaller, too.
Source: "{#Package}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\OxiVR"; Filename: "{app}\oxivr.exe"

[Run]
Filename: "{app}\oxivr.exe"; Flags: nowait skipifsilent

[Code]
const
  TOKEN_QUERY = 8;
  TokenElevationType = 18;
  TokenElevationTypeFull = 2;

var
  IsDataUnwanted: Boolean;
  // Whether there is an installed copy. Its page has no other folder to choose.
  IsInstalled: Boolean;
  // What the button of the page says.
  ButtonText: String;

function GetCurrentProcess: THandle;
external 'GetCurrentProcess@kernel32.dll stdcall';

function CloseHandle(Handle: THandle): BOOL;
external 'CloseHandle@kernel32.dll stdcall';

function OpenProcessToken(Process: THandle; Access: DWORD; var Token: THandle): BOOL;
external 'OpenProcessToken@advapi32.dll stdcall';

function GetTokenInformation(Token: THandle; Kind: Integer; var Info: DWORD; Size: DWORD; var Needed: DWORD): BOOL;
external 'GetTokenInformation@advapi32.dll stdcall';

// Inno Setup alone still shows boxes in a silent run, so every box of this script asks here first.
function IsSilent: Boolean;
begin
  // Each of the two exists only in its own program.
  if IsUninstaller then
    Result := UninstallSilent
  else
    Result := WizardSilent;
end;

// Whether this process has got administrator rights through UAC. Without UAC there is no such border.
function IsElevated: Boolean;
var
  Token: THandle;
  Kind, Needed: DWORD;
begin
  Result := False;
  if OpenProcessToken(GetCurrentProcess, TOKEN_QUERY, Token) then begin
    if GetTokenInformation(Token, TokenElevationType, Kind, 4, Needed) then
      Result := Kind = TokenElevationTypeFull;
    CloseHandle(Token);
  end;
end;

// Elevated, OxiVR could land in the account of another user, and its window would run elevated.
function MayRun: Boolean;
begin
  Result := not IsElevated;
  if not Result then begin
    Log(CustomMessage('Elevated'));
    if not IsSilent then
      MsgBox(CustomMessage('Elevated'), mbError, MB_OK);
  end;
end;

// Whether Windows lets us write each program and library of OxiVR. It refuses that for one that runs.
function CanWriteAll: Boolean;
var
  Found: TFindRec;
begin
  Result := True;
  if FindFirst(ExpandConstant('{app}\oxivr*'), Found) then
    try
      repeat
        // Opens the file and changes nothing.
        if Found.Attributes and FILE_ATTRIBUTE_DIRECTORY = 0 then
          Result := SaveStringToFile(ExpandConstant('{app}\') + Found.Name, '', True);
        if not Result then
          Log('In use: ' + Found.Name);
      until not Result or not FindNext(Found);
    finally
      FindClose(Found);
    end;
end;

// Asks the player to close OxiVR and the games until they are closed or the player cancels.
function IsFree: Boolean;
var
  Text: String;
begin
  if IsUninstaller then
    Text := CustomMessage('InUseUninstall')
  else
    Text := CustomMessage('InUseSetup');
  Result := CanWriteAll;
  while not Result and not IsSilent do begin
    // mbConfirmation is the kind without an icon.
    if TaskDialogMsgBox(CustomMessage('InUse'), Text, mbConfirmation, MB_RETRYCANCEL, [], 0) <> IDRETRY then
      Exit;
    Result := CanWriteAll;
  end;
end;

// Whether the player may write to this folder, or to the one where Setup would make it. Leaves
// nothing behind.
function CanWrite(Folder: String): Boolean;
var
  Probe: String;
begin
  while not DirExists(Folder) and (ExtractFileDir(Folder) <> Folder) do
    Folder := ExtractFileDir(Folder);
  Probe := GenerateUniqueName(Folder, '.tmp');
  Result := CreateDir(Probe) and RemoveDir(Probe);
end;

procedure ShowFolder;
var
  Shown: TNewStaticText;
begin
  Shown := WizardForm.SelectDirBrowseLabel;
  Shown.Caption := MinimizePathName(WizardForm.DirEdit.Text, Shown.Font, Shown.Width);
end;

procedure ChangeFolder(Sender: TObject);
var
  Folder: String;
begin
  // The folder of OxiVR itself is not there yet.
  Folder := ExtractFileDir(WizardForm.DirEdit.Text);
  if BrowseForFolder('', Folder, True) then begin
    if not SameText(ExtractFileName(Folder), 'OxiVR') then
      Folder := AddBackslash(Folder) + 'OxiVR';
    WizardForm.DirEdit.Text := Folder;
    ShowFolder;
  end;
end;

// Fills the page for an installed copy. Returns whether there is one.
function ShowInstalled: Boolean;
var
  Page: TWizardPage;
  Installed: String;
  OldVersion, NewVersion: Int64;
begin
  Result := (WizardForm.PrevAppDir <> '') and
    FileExists(AddBackslash(WizardForm.PrevAppDir) + 'oxivr.exe') and
    RegQueryStringValue(HKCU, ExpandConstant('Software\Microsoft\Windows\CurrentVersion\Uninstall\{#SetupSetting("AppId")}_is1'), 'DisplayVersion', Installed);
  if not Result then
    Exit;
  // Also against /DIR=, or two copies would share one entry in Windows.
  WizardForm.DirEdit.Text := WizardForm.PrevAppDir;
  Page := PageFromID(wpSelectDir);
  StrToVersion(Installed, OldVersion);
  StrToVersion('{#Version}', NewVersion);
  if OldVersion = NewVersion then
    Page.Caption := CustomMessage('Again')
  else begin
    Page.Description := FmtMessage(CustomMessage('FromTo'), [Installed, '{#Version}']);
    if OldVersion < NewVersion then begin
      Page.Caption := CustomMessage('Update');
      ButtonText := CustomMessage('UpdateButton');
    end else
      Page.Caption := CustomMessage('Older');
  end;
end;

// The part that each page has: the icon, and beside it the title and what is below it.
procedure PlaceHeader(Panel: TPanel; Icon: TBitmapImage; Title, Below: TNewStaticText; Width: Integer);
var
  Margin, Left: Integer;
begin
  Margin := ScaleX(20);
  Left := Margin + ScaleX(82);
  Panel.Height := ScaleY(100);
  Icon.SetBounds(Margin, ScaleY(20), ScaleY(64), ScaleY(64));
  Title.Font.Name := 'Segoe UI Semibold';
  Title.Font.Style := [];
  Title.Font.Size := 15;
  Title.SetBounds(Left, ScaleY(18), Width - Left - Margin, ScaleY(28));
  Below.SetBounds(Left, ScaleY(50), Width - Left - Margin, ScaleY(36));
end;

// Shows a bar in place of the text below the title.
procedure PlaceBar(Bar: TNewProgressBar; Panel: TPanel; Below: TNewStaticText);
begin
  Below.Visible := False;
  Bar.Parent := Panel;
  Bar.SetBounds(Below.Left, ScaleY(58), Below.Width, ScaleY(6));
end;

procedure InitializeWizard;
var
  Form: TWizardForm;
  Margin, Header, Bottom: Integer;
begin
  Form := WizardForm;
  ButtonText := SetupMessage(msgButtonNext);
  IsInstalled := ShowInstalled;

  // The size first, because Windows moves the parts that hang at the bottom along with it.
  Margin := ScaleX(20);
  Header := ScaleY(100);
  Bottom := Header;
  if not IsInstalled then
    Bottom := Bottom + Form.DirBrowseButton.Height + ScaleY(16);
  Form.ClientWidth := ScaleX(440);
  Form.ClientHeight := Bottom + Form.NextButton.Height + ScaleY(20);
  Form.OuterNotebook.Height := Bottom;

  PlaceHeader(Form.MainPanel, Form.WizardSmallBitmapImage, Form.PageNameLabel, Form.PageDescriptionLabel, Form.ClientWidth);

  // Below it only the folder and its button, and nothing for an installed copy.
  if IsInstalled then
    Form.InnerNotebook.Visible := False
  else begin
    Form.SelectDirBitmapImage.Visible := False;
    Form.SelectDirLabel.Visible := False;
    Form.DirEdit.Visible := False;
    Form.DiskSpaceLabel.Visible := False;
    Form.InnerNotebook.SetBounds(Margin, Header, Form.ClientWidth - 2 * Margin, Form.DirBrowseButton.Height);
    Form.DirBrowseButton.Left := Form.InnerNotebook.Width - Form.DirBrowseButton.Width;
    Form.DirBrowseButton.Top := 0;
    Form.DirBrowseButton.OnClick := @ChangeFolder;
    Form.SelectDirBrowseLabel.WordWrap := False;
    Form.SelectDirBrowseLabel.SetBounds(0, ScaleY(4), Form.DirBrowseButton.Left - ScaleX(10), ScaleY(16));
    ShowFolder;
  end;

  Form.CancelButton.Left := Form.ClientWidth - Margin - Form.CancelButton.Width;
  Form.CancelButton.Top := Bottom;
  Form.NextButton.Left := Form.CancelButton.Left - ScaleX(8) - Form.NextButton.Width;
  Form.NextButton.Top := Bottom;
end;

function InitializeSetup: Boolean;
begin
  Result := MayRun;
  // Inno Setup shows a box for a second installer, also in a silent run.
  if Result and WizardSilent and CheckForMutexes('OxiVR-Setup') then begin
    Log('Another installer of OxiVR runs.');
    Result := False;
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  case CurPageID of
    wpSelectDir: begin
      WizardForm.NextButton.Caption := ButtonText;
      // Setup gives the focus to the first button, and Enter would open the folder dialog.
      WizardForm.ActiveControl := WizardForm.NextButton;
    end;
    // Only the icon, the title and the bar. Setup has already greyed out the X of the window.
    wpInstalling: begin
      WizardForm.CancelButton.Visible := False;
      WizardForm.InnerNotebook.Visible := False;
      WizardForm.ClientHeight := ScaleY(104);
      WizardForm.OuterNotebook.Height := WizardForm.ClientHeight;
      PlaceBar(WizardForm.ProgressGauge, WizardForm.MainPanel, WizardForm.PageDescriptionLabel);
    end;
  end;
end;

// Nothing has changed yet, so there is nothing to ask.
procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  Confirm := False;
end;

// Not in PrepareToInstall, because Setup shows its text in a box in a silent run, too.
function NextButtonClick(CurPageID: Integer): Boolean;
var
  Text: String;
begin
  Result := True;
  if CurPageID <> wpSelectDir then
    Exit;
  if CanWrite(ExpandConstant('{app}')) then
    Result := IsFree
  else begin
    Result := False;
    Log('Cannot write to ' + ExpandConstant('{app}'));
    if IsInstalled then
      Text := CustomMessage('NoAccessInstalled')
    else
      Text := CustomMessage('NoAccess');
    if not IsSilent then
      MsgBox(Text, mbError, MB_OK);
  end;
end;

// The same as the page with the progress of Setup.
procedure InitializeUninstallProgressForm;
var
  Form: TUninstallProgressForm;
begin
  Form := UninstallProgressForm;
  Form.CancelButton.Visible := False;
  Form.InnerNotebook.Visible := False;
  Form.ClientWidth := ScaleX(440);
  Form.ClientHeight := ScaleY(104);
  Form.OuterNotebook.Height := Form.ClientHeight;
  // Inno Setup has loaded a small picture, which would be blurred. It takes none larger than the
  // place for it, and PlaceHeader shrinks both.
  Form.WizardSmallBitmapImage.SetBounds(0, 0, 256, 256);
  InitializeBitmapImageFromIcon(Form.WizardSmallBitmapImage, ExpandConstant('{app}\oxivr.ico'), clNone, [256]);
  PlaceHeader(Form.MainPanel, Form.WizardSmallBitmapImage, Form.PageNameLabel, Form.PageDescriptionLabel, Form.ClientWidth);
  PlaceBar(Form.ProgressBar, Form.MainPanel, Form.PageDescriptionLabel);
end;

function InitializeUninstall: Boolean;
begin
  Result := MayRun and IsFree;
end;

// The folder of OxiVR's own files. The programs of OxiVR read the same variable.
function DataFolder: String;
begin
  Result := ExpandConstant('{%LOCALAPPDATA|{localappdata}}\OxiVR');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Player, Broken: String;
  Code: Integer;
begin
  Player := DataFolder + '\player.json';
  Broken := DataFolder + '\player.broken.json';
  case CurUninstallStep of
    // After the question of Inno Setup, before the first change.
    usAppMutexCheck: begin
      if not UninstallSilent and (FileExists(Player) or FileExists(Broken)) then
        case TaskDialogMsgBox(CustomMessage('KeepData'), CustomMessage('KeepDataText'), mbConfirmation,
          MB_YESNOCANCEL, [CustomMessage('Keep'), CustomMessage('Delete')], 0) of
          IDNO: IsDataUnwanted := True;
          IDCANCEL: Abort;
        end;
      // A game may have started while a question was open.
      if not IsFree then
        Abort;
    end;
    // Before the first file goes.
    usUninstall:
      if Exec(ExpandConstant('{app}\oxivr.exe'), '--unregister', '', SW_HIDE, ewWaitUntilTerminated, Code) then
        Log('oxivr.exe --unregister ended with ' + IntToStr(Code))
      else
        Log('oxivr.exe --unregister did not start: ' + SysErrorMessage(Code));
    usPostUninstall: begin
      DelTree(DataFolder + '\logs', True, True, True);
      DelTree(DataFolder + '\*.tmp', False, True, False);
      DeleteFile(DataFolder + '\games.json');
      DeleteFile(DataFolder + '\oxivr.vrmanifest');
      if IsDataUnwanted then begin
        DeleteFile(Player);
        DeleteFile(Broken);
      end;
      // Only an empty folder goes.
      RemoveDir(DataFolder);
    end;
  end;
end;
