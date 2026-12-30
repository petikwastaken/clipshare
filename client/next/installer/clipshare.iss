; Clipshare installer with the built-in recorder (Inno Setup 6). Built by next\dist.ps1:
;   ISCC.exe /DAppVersion=0.2.0 /DSrc=<files> /DOut=<dist> next\installer\clipshare.iss
; Per user, no admin: %LOCALAPPDATA%\Programs\Clipshare Next. Data stays in %APPDATA%\Clipshare Next and
; %LOCALAPPDATA%\Clipshare Next (removed on uninstall only when the user says so).
; Start with Windows is set by the client itself at its first start, and changed only in its settings.
; Keep this file UTF-8 with BOM (Inno reads files without BOM as ANSI).

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif
#ifndef Src
  #define Src "..\..\dist\Clipshare Next"
#endif
#ifndef Out
  #define Out "..\..\dist"
#endif
; Other names only for trying the installer next to the real one.
#ifndef Data
  #define Data "Clipshare Next"
#endif
#ifndef Title
  #define Title "Clipshare Client"
#endif
#ifndef Id
  #define Id "{B0C8C0A4-6D0E-4E0B-9B0F-2C6A7F1D5E93}"
#endif
; The older client (up to 0.1.1, only in the git history).
#ifndef OldId
  #define OldId "{6F1E7C2A-3B5D-4E8F-9A1C-C11B5A4E0D27}"
#endif
#ifndef OldData
  #define OldData "Clipshare"
#endif

[Setup]
AppId={{#Id}
AppName={#Title}
AppVersion={#AppVersion}
AppVerName={#Title} {#AppVersion}
AppPublisher=Clipshare
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Data}
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 2004: what the recorder falls back to (Windows.Graphics.Capture with the cursor) needs it.
MinVersion=10.0.19041
SetupIconFile=..\ui\icons\icon.ico
UninstallDisplayIcon={app}\clipshare-next.exe
UninstallDisplayName={#Title}
WizardStyle=modern
Compression=lzma2/ultra64
SolidCompression=yes
OutputDir={#Out}
OutputBaseFilename=Clipshare-{#AppVersion}-setup
; The running client is closed by [Code], not by Restart Manager dialogs.
CloseApplications=no
RestartApplications=no
; As Windows, no question. The language of the last install would win otherwise.
ShowLanguageDialog=no
UsePreviousLanguage=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "cs"; MessagesFile: "compiler:Languages\Czech.isl"

[CustomMessages]
en.Replace=Replace the older Clipshare Client (keeps your sign-in, settings and waiting clips)
cs.Replace=Nahradit staršího Clipshare Client (přihlášení, nastavení i čekající klipy zůstanou)
en.Desktop=Create a desktop shortcut
cs.Desktop=Vytvořit zástupce na ploše
en.Launch=Open Clipshare
cs.Launch=Otevřít Clipshare
en.RemoveData=Also remove the sign-in, settings, your sounds and the clip queue?%n%nYour clips on disk and on the Clipshare website stay.
cs.RemoveData=Smazat i přihlášení, nastavení, vlastní zvuky a frontu klipů?%n%nKlipy na disku ani na webu Clipshare se nesmažou.
en.NoWebView=Clipshare needs Microsoft Edge WebView2 Runtime, which is missing on this PC.%n%nThe download page opens now. Install it, then start Clipshare from the Start menu.
cs.NoWebView=Clipshare potřebuje Microsoft Edge WebView2 Runtime, který na tomhle PC chybí.%n%nTeď se otevře stránka ke stažení. Nainstaluj ho a pak spusť Clipshare z nabídky Start.

[Tasks]
; Both clients at once would upload the same clips twice.
Name: "replace"; Description: "{cm:Replace}"; Check: HasOld
Name: "desktop"; Description: "{cm:Desktop}"; Flags: unchecked; Check: not IsUpgrade

[Files]
Source: "{#Src}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Title}"; Filename: "{app}\clipshare-next.exe"; Parameters: "--show"
Name: "{autodesktop}\{#Title}"; Filename: "{app}\clipshare-next.exe"; Parameters: "--show"; Tasks: desktop

[InstallDelete]
; Until 0.2.5 the shortcuts were called just "Clipshare".
Type: files; Name: "{autoprograms}\Clipshare.lnk"
Type: files; Name: "{autodesktop}\Clipshare.lnk"

[Registry]
; The app speaks as Windows does; another language is picked in its first run or its settings (`Language` here).
Root: HKCU; Subkey: "Software\{#Data}"; Flags: uninsdeletekey

[Run]
; Silent installs start it in CurStepChanged: entries here without `postinstall` run before the older client is replaced.
Filename: "{app}\clipshare-next.exe"; Parameters: "--show"; Description: "{cm:Launch}"; Flags: nowait postinstall; Check: not WizardSilent

[UninstallDelete]
Type: dirifempty; Name: "{app}"

[Code]
const
  Uninstalls = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\';
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function IsUpgrade: Boolean;
begin
  Result := RegValueExists(HKCU, Uninstalls + '{#Id}_is1', 'UninstallString');
end;

function OldUninstaller: String;
begin
  if not RegQueryStringValue(HKCU, Uninstalls + '{#OldId}_is1', 'UninstallString', Result) then
    Result := '';
end;

function HasOld: Boolean;
begin
  Result := OldUninstaller <> '';
end;

{ Ends what still runs from our folder. Only by the path: a build of a developer elsewhere is not ours to kill. }
procedure KillOurs(Mask: String);
var
  Locator, Service, Found, One: Variant;
  I: Integer;
  Path: String;
begin
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\CIMV2');
    Found := Service.ExecQuery('SELECT * FROM Win32_Process WHERE Name LIKE ''' + Mask + '''');
    for I := 0 to Found.Count - 1 do
    begin
      One := Found.ItemIndex(I);
      if not VarIsNull(One.ExecutablePath) then
      begin
        Path := One.ExecutablePath;
        if Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Path)) = 1 then
          One.Terminate();
      end;
    end;
  except
    Log('cannot list processes: ' + GetExceptionMessage);
  end;
end;

{ The window first (it would start the background process again), then that one gracefully, force as a fallback. }
procedure StopClient(Args: String);
var
  Code: Integer;
  Exe: String;
begin
  KillOurs('clipshare-next-ui.exe');
  Exe := ExpandConstant('{app}\clipshare-next.exe');
  if FileExists(Exe) then
    Exec(Exe, Args, '', SW_HIDE, ewWaitUntilTerminated, Code);
  KillOurs('clipshare-%');
end;

function HasWebView2: Boolean;
var
  V: String;
begin
  Result :=
    (RegQueryStringValue(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) and (V <> '') and (V <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) and (V <> '') and (V <> '0.0.0.0'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopClient('--quit');
  Result := '';
end;

{ The older client: its data is read by the new one and stays, only the program goes away. }
procedure ReplaceOld;
var
  Code, I: Integer;
  Old: String;
begin
  Exec(ExpandConstant('{app}\clipshare-next.exe'), '--take-over', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Old := RemoveQuotes(OldUninstaller);
  if FileExists(Old) then
  begin
    Exec(Old, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Code);
    { The uninstaller goes on in a copy of itself. }
    for I := 1 to 50 do
      if HasOld then
        Sleep(200);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
  Args: String;
begin
  if CurStep <> ssPostInstall then
    Exit;
  { A copy started from another folder would keep running instead of this one. }
  StopClient('--quit');
  if WizardIsTaskSelected('replace') then
  begin
    ReplaceOld;
    { The older client's uninstaller takes its shortcut of the same name with it. }
    if not FileExists(ExpandConstant('{autoprograms}\{#Title}.lnk')) then
      CreateShellLink(ExpandConstant('{autoprograms}\{#Title}.lnk'), '', ExpandConstant('{app}\clipshare-next.exe'), '--show', ExpandConstant('{app}'), '', 0, SW_SHOWNORMAL);
  end;
  if not HasWebView2 and not WizardSilent then
  begin
    MsgBox(CustomMessage('NoWebView'), mbInformation, MB_OK);
    ShellExec('open', 'https://developer.microsoft.com/microsoft-edge/webview2/', '', '', SW_SHOWNORMAL, ewNoWait, Code);
  end;
  if WizardSilent then
  begin
    { An update started in the window (/SHOW=1) opens it again. }
    if ExpandConstant('{param:SHOW|0}') = '1' then
      Args := '--show';
    Exec(ExpandConstant('{app}\clipshare-next.exe'), Args, '', SW_SHOWNORMAL, ewNoWait, Code);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Start: String;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  if not UninstallSilent and (MsgBox(CustomMessage('RemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then
    StopClient('--remove-data')
  else
    StopClient('--quit');
  if RegQueryStringValue(HKCU, RunKey, '{#Data}', Start) and (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Start)) > 0) then
    RegDeleteValue(HKCU, RunKey, '{#Data}');
end;
