; Installs for the current user only, so it never asks for an administrator.
; Built by scripts/installer.ps1, which defines AppName, AppVersion, DataName, Source and Notices.

; The name before the change. An update cleans up what carried it.
#define OldName "BatteryHub"
#define Agent "hub-agent.exe"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"

[Setup]
; Identifies the app across versions. Never change it, not even with a new name.
AppId={{57E8BE57-4B0D-4E6C-9C61-3D3F1D3A4C0B}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName} contributors
AppPublisherURL=https://github.com/BirdRa1n/DeskHub
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.18362
OutputBaseFilename={#AppName}-{#AppVersion}-setup
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#Agent}
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
en.Autostart=Start with Windows, in the background
pt.Autostart=Iniciar com o Windows, em segundo plano
es.Autostart=Iniciar con Windows, en segundo plano
de.Autostart=Mit Windows im Hintergrund starten
en.RemoveData=Also delete your settings, profiles and battery history?
pt.RemoveData=Apagar também suas configurações, perfis e histórico de bateria?
es.RemoveData=¿Eliminar también tus ajustes, perfiles e historial de batería?
de.RemoveData=Auch Ihre Einstellungen, Profile und den Akkuverlauf löschen?
en.StillRunning=%1 could not be closed. Quit it from its tray icon and try again.
pt.StillRunning=Não foi possível fechar o %1. Saia dele pelo ícone da bandeja e tente de novo.
es.StillRunning=No se pudo cerrar %1. Ciérralo desde su icono de la bandeja e inténtalo de nuevo.
de.StillRunning=%1 konnte nicht geschlossen werden. Beenden Sie es über sein Symbol im Infobereich und versuchen Sie es erneut.

en.HelperStays=The service for the lights and fans inside the computer is still installed. To remove it, install {#AppName} again and turn it off in the settings.
pt.HelperStays=O serviço das luzes e ventoinhas de dentro do computador continua instalado. Para removê-lo, instale o {#AppName} de novo e desligue-o nas configurações.
es.HelperStays=El servicio de las luces y los ventiladores de dentro del ordenador sigue instalado. Para quitarlo, instala {#AppName} de nuevo y desactívalo en los ajustes.
de.HelperStays=Der Dienst für Beleuchtung und Lüfter im Computer ist noch installiert. Um ihn zu entfernen, installieren Sie {#AppName} erneut und schalten Sie ihn in den Einstellungen aus.

[Tasks]
; Asked once. Later the user decides in the tray menu, and an update does not change that.
Name: "autostart"; Description: "{cm:Autostart}"; Check: not IsUpdate
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Source}\hub-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
; Only installs its service when the user turns it on in the settings.
Source: "{#Source}\hub-helper.exe"; DestDir: "{app}"; Flags: ignoreversion
; Starts only for devices whose lights the user turned on with the controllers of OpenRGB.
Source: "{#Source}\hub-usb-lights.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\hub-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\crates\hub-openrgb\licenses\LGPL-2.1.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\NOTICE"; DestDir: "{app}"; DestName: "NOTICE.txt"; Flags: ignoreversion
Source: "{#Notices}"; DestDir: "{app}"; DestName: "THIRD-PARTY.txt"; Flags: ignoreversion
; Last, because its version is the one that counts for updates.
Source: "{#Source}\{#Agent}"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
Type: files; Name: "{userprograms}\{#OldName}.lnk"; Check: IsUpdate
Type: files; Name: "{userdesktop}\{#OldName}.lnk"; Check: IsUpdate

[Icons]
Name: "{userprograms}\{#AppName}"; Filename: "{app}\{#Agent}"
Name: "{userdesktop}\{#AppName}"; Filename: "{app}\{#Agent}"; Tasks: desktopicon

[Registry]
; The same as in autostart.rs.
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#Agent}"" --background"; Tasks: autostart

[Run]
Filename: "{app}\{#Agent}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; A silent update brings back the agent that it closed.
Filename: "{app}\{#Agent}"; Parameters: "{code:StartOptions}"; Flags: nowait; Check: ShouldRestart

[Code]
var
  WasRunning, Installed: Boolean;

function IsUpdate: Boolean;
begin
  Result := RegKeyExists(HKCU,
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\{57E8BE57-4B0D-4E6C-9C61-3D3F1D3A4C0B}_is1');
end;

function ShouldRestart: Boolean;
begin
  Result := WasRunning and WizardSilent;
end;

{ The app sets OPENWINDOW when the user asked for the update in its window. }
function StartOptions(Param: String): String;
begin
  Result := '--background';
  if ExpandConstant('{param:OPENWINDOW|0}') = '1' then
    Result := '';
end;

{ Asks the installed agent, which speaks the same protocol as the one that is running.
  Its exit code is 0 when none runs any more. }
function StopAgent: Boolean;
var
  Code: Integer;
  Agent: String;
begin
  Agent := ExpandConstant('{app}\{#Agent}');
  Result := not FileExists(Agent)
    or (Exec(Agent, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0));
end;

{ A file of a running program cannot be opened for writing. }
function InUse(FileName: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(FileName) then
    try
      Stream := TFileStream.Create(FileName, fmOpenReadWrite or fmShareDenyNone);
      Stream.Free;
    except
      Result := True;
    end;
end;

function IsRunning: Boolean;
begin
  Result := InUse(ExpandConstant('{app}\{#Agent}'));
end;

{ The first installed file that cannot be replaced. A window can take seconds to end. }
function FirstInUse: String;
var
  Found: TFindRec;
  Tries: Integer;
begin
  for Tries := 1 to 60 do
  begin
    Result := '';
    if FindFirst(ExpandConstant('{app}\*'), Found) then
      try
        repeat
          if (Found.Attributes and FILE_ATTRIBUTE_DIRECTORY = 0)
            and InUse(ExpandConstant('{app}\') + Found.Name) then
            Result := Found.Name;
        until (Result <> '') or not FindNext(Found);
      finally
        FindClose(Found);
      end;
    if Result = '' then
      Exit;
    Sleep(250);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  WasRunning := IsRunning;
  if not StopAgent then
    Result := FmtMessage(CustomMessage('StillRunning'), ['{#AppName}'])
  else if WizardSilent then
  begin
    { Setup does not bring back what it replaced, so it only begins when it can finish. With a
      user, it asks what to do instead. }
    Result := FirstInUse;
    if Result <> '' then
      Result := FmtMessage(CustomMessage('StillRunning'), [Result]);
  end;
end;

{ Whether an entry starts this copy. One of another copy stays. }
function StartsThis(Name: String; var Command: String): Boolean;
begin
  Result := RegQueryStringValue(HKCU, '{#RunKey}', Name, Command)
    and (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Command)) > 0);
end;

procedure CurStepChanged(Step: TSetupStep);
var
  Command: String;
begin
  if Step = ssPostInstall then
    Installed := True;
  if (Step = ssPostInstall) and StartsThis('{#OldName}', Command) then
  begin
    RegWriteStringValue(HKCU, '{#RunKey}', '{#AppName}', Command);
    RegDeleteValue(HKCU, '{#RunKey}', '{#OldName}');
  end;
end;

{ A silent update that failed after closing the agent brings the old one back. }
procedure DeinitializeSetup;
var
  Code: Integer;
begin
  if WasRunning and not Installed then
    if WizardSilent and not IsRunning then
      Exec(ExpandConstant('{app}\{#Agent}'), '--background', '', SW_HIDE, ewNoWait, Code);
end;

{ Only the files of this program, as another one can use a folder with the same name. }
procedure DeleteData(Folder: String);
begin
  DeleteFile(Folder + '\devices.json');
  DeleteFile(Folder + '\desk.json');
  DeleteFile(Folder + '\places.json');
  DeleteFile(Folder + '\fans.json');
  DeleteFile(Folder + '\borrowed.json');
  DeleteFile(Folder + '\joined.json');
  DeleteFile(Folder + '\settings.json');
  DeleteFile(Folder + '\history.txt');
  DeleteFile(Folder + '\update.json');
  DeleteFile(Folder + '\update.log');
  DelTree(Folder + '\updates', True, True, True);
  DelTree(Folder + '\*.new', False, True, False);
  DelTree(Folder + '\*.json.broken', False, True, False);
  RemoveDir(Folder);
end;

function InitializeUninstall: Boolean;
begin
  Result := StopAgent;
  if not Result then
    SuppressibleMsgBox(FmtMessage(CustomMessage('StillRunning'), ['{#AppName}']), mbError, MB_OK, IDOK);
end;

{ The service runs with all rights, so it never stays behind silently. Windows asks the user. }
procedure RemoveHelper;
var
  Code: Integer;
begin
  if RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\{#DataName}-helper')
    and not (Exec(ExpandConstant('{app}\hub-helper.exe'), '--uninstall', '', SW_HIDE, ewWaitUntilTerminated, Code)
      and (Code = 0)) then
    SuppressibleMsgBox(CustomMessage('HelperStays'), mbInformation, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Command: String;
begin
  if Step = usUninstall then
    RemoveHelper;
  if Step <> usPostUninstall then
    Exit;
  { The tray menu can also have written it. }
  if StartsThis('{#AppName}', Command) then
    RegDeleteValue(HKCU, '{#RunKey}', '{#AppName}');
  { Silently, the data stays. }
  if DirExists(ExpandConstant('{localappdata}\{#DataName}'))
    and (SuppressibleMsgBox(CustomMessage('RemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
    DeleteData(ExpandConstant('{localappdata}\{#DataName}'));
end;
