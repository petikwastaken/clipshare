; Clipshare installer (Inno Setup 6). Built by dist.ps1:
;   ISCC.exe /DAppVersion=0.1.0 /DSrc=<dist\Clipshare> /DOut=<dist> installer\clipshare.iss
; Per user, no admin: %LOCALAPPDATA%\Programs\Clipshare. Data stays in
; %APPDATA%\Clipshare and %LOCALAPPDATA%\Clipshare (removed on uninstall only when the user says so).
; Autostart is the same HKCU Run value "Clipshare" as the switch in the window's settings.
; Keep this file UTF-8 with BOM (Inno reads files without BOM as ANSI).

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef Src
  #define Src "..\dist\Clipshare"
#endif
#ifndef Out
  #define Out "..\dist"
#endif

[Setup]
; Same id (single brace) in IsUpgrade below.
AppId={{6F1E7C2A-3B5D-4E8F-9A1C-C11B5A4E0D27}
AppName=Clipshare Client
AppVersion={#AppVersion}
AppVerName=Clipshare Client {#AppVersion}
AppPublisher=Clipshare
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Clipshare
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\ui\icons\icon.ico
UninstallDisplayIcon={app}\clipshare.exe
UninstallDisplayName=Clipshare Client
WizardStyle=modern
Compression=lzma2/ultra64
SolidCompression=yes
OutputDir={#Out}
OutputBaseFilename=Clipshare-{#AppVersion}-setup
; The running client is closed by [Code] (clipshare.exe --quit), not by Restart Manager dialogs.
CloseApplications=no
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "cs"; MessagesFile: "compiler:Languages\Czech.isl"

[CustomMessages]
en.Autostart=Start Clipshare with Windows (recommended, so clips get uploaded)
cs.Autostart=Spouštět Clipshare s Windows (doporučeno, aby se klipy nahrávaly)
en.Desktop=Create a desktop shortcut
cs.Desktop=Vytvořit zástupce na ploše
en.Launch=Open Clipshare Client
cs.Launch=Otevřít Clipshare Client
en.RemoveData=Also remove the sign-in, settings and the clip queue?%n%nYour clips on disk and on the Clipshare website stay.
cs.RemoveData=Smazat i přihlášení, nastavení a frontu klipů?%n%nKlipy na disku ani na webu Clipshare se nesmažou.
en.NoWebView=Clipshare needs Microsoft Edge WebView2 Runtime, which is missing on this PC.%n%nThe download page opens now. Install it, then start Clipshare Client from the Start menu.
cs.NoWebView=Clipshare potřebuje Microsoft Edge WebView2 Runtime, který na tomhle PC chybí.%n%nTeď se otevře stránka ke stažení. Nainstaluj ho a pak spusť Clipshare Client z nabídky Start.

[Tasks]
; Only on the first install: later updates keep what the user set in the window.
Name: "autostart"; Description: "{cm:Autostart}"; Check: not IsUpgrade
Name: "desktop"; Description: "{cm:Desktop}"; Flags: unchecked; Check: not IsUpgrade

[Files]
Source: "{#Src}\clipshare.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Src}\clipshare-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Src}\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Src}\ffmpeg-*.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Clipshare Client"; Filename: "{app}\clipshare.exe"
Name: "{autodesktop}\Clipshare Client"; Filename: "{app}\clipshare.exe"; Tasks: desktop

; Shortcuts of versions named just "Clipshare".
[InstallDelete]
Type: files; Name: "{autoprograms}\Clipshare.lnk"
Type: files; Name: "{autodesktop}\Clipshare.lnk"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Clipshare"; ValueData: """{app}\clipshare.exe"""; Tasks: autostart

[Run]
; Interactive install: start and open the window (sign-in / setup). Silent update: just start again.
Filename: "{app}\clipshare.exe"; Parameters: "--show"; Description: "{cm:Launch}"; Flags: nowait postinstall; Check: not WizardSilent
Filename: "{app}\clipshare.exe"; Flags: nowait; Check: WizardSilent

[UninstallDelete]
Type: dirifempty; Name: "{app}"

[Code]
function IsUpgrade: Boolean;
begin
  Result := RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6F1E7C2A-3B5D-4E8F-9A1C-C11B5A4E0D27}_is1', 'UninstallString');
end;

procedure KillWindow;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im clipshare-ui.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

{ Close the client gracefully (it ends its ffmpeg too), force only as a fallback. }
procedure StopClient(Args: String);
var
  Code: Integer;
  Exe: String;
begin
  KillWindow;
  Exe := ExpandConstant('{app}\clipshare.exe');
  if FileExists(Exe) then
    Exec(Exe, Args, '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im clipshare.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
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

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep = ssPostInstall) and not HasWebView2 and not WizardSilent then
  begin
    MsgBox(CustomMessage('NoWebView'), mbInformation, MB_OK);
    ShellExec('open', 'https://developer.microsoft.com/microsoft-edge/webview2/', '', '', SW_SHOWNORMAL, ewNoWait, Code);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    if not UninstallSilent and (MsgBox(CustomMessage('RemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then
      StopClient('--remove-data')
    else
      StopClient('--quit');
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Clipshare');
  end;
end;
