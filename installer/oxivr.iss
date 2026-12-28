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
; One page with the button "Install", then the progress, then the window of OxiVR.
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableFinishedPage=yes
DirExistsWarning=no
AllowCancelDuringInstall=no
; IsFree asks the player instead. Nothing is closed by force.
CloseApplications=no
SetupMutex=OxiVR-Setup
UsePreviousLanguage=no
; Without windows11, which replaces the message boxes of Windows in the light theme.
WizardStyle=modern dynamic
WizardSizePercent=100
SetupIconFile=..\crates\oxivr-app\oxivr.ico
WizardSmallImageFile=..\crates\oxivr-app\oxivr.png
; Without it, Inno Setup shows its own picture in the dark theme.
WizardSmallImageFileDynamicDark=..\crates\oxivr-app\oxivr.png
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
WizardReady=OxiVR
ReadyLabel2b=
en.ReadyLabel1=One click and it is done.
pl.ReadyLabel1=Jedno kliknięcie i gotowe.
en.WinVersionTooLowError=OxiVR needs 64-bit Windows 11.
pl.WinVersionTooLowError=OxiVR wymaga 64-bitowego Windows 11.
en.OnlyOnTheseArchitectures=OxiVR needs 64-bit Windows 11.
pl.OnlyOnTheseArchitectures=OxiVR wymaga 64-bitowego Windows 11.
en.ConfirmUninstall=Uninstall OxiVR?
pl.ConfirmUninstall=Odinstalować OxiVR?
en.UninstalledAll=OxiVR is uninstalled.
pl.UninstalledAll=OxiVR odinstalowane.
en.UninstalledMost=OxiVR is uninstalled. Some files are left.
pl.UninstalledMost=OxiVR odinstalowane. Część plików została.

[CustomMessages]
en.InUse=Close OxiVR and the running games.
pl.InUse=Zamknij OxiVR i uruchomione gry.
en.Elevated=Start it without administrator rights.
pl.Elevated=Uruchom bez uprawnień administratora.
en.KeepData=Also delete your names of games, added games and chosen runtimes?
pl.KeepData=Usunąć też Twoje nazwy gier, dodane gry i wybrane środowiska?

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
begin
  Result := CanWriteAll;
  while not Result and not IsSilent do begin
    if MsgBox(CustomMessage('InUse'), mbError, MB_RETRYCANCEL) <> IDRETRY then
      Exit;
    Result := CanWriteAll;
  end;
end;

procedure InitializeWizard;
begin
  // The two pages have one line each.
  WizardForm.ClientHeight := WizardForm.ClientHeight - ScaleY(170);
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

// Not in PrepareToInstall, because Setup shows its text in a box in a silent run, too.
function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := (CurPageID <> wpReady) or IsFree;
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
        IsDataUnwanted := MsgBox(CustomMessage('KeepData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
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
