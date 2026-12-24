; Installs for the current user only, so it never asks for an administrator.
; Built by scripts/installer.ps1, which defines AppName, AppVersion, DataName, Source, Notices and Art.
; What the user sees is in window.iss. An update runs silently and shows nothing of it.

; The name before the change. An update cleans up what carried it.
#define OldName "BatteryHub"
#define Agent "hub-agent.exe"
#ifndef Id
  #define Id "{57E8BE57-4B0D-4E6C-9C61-3D3F1D3A4C0B}"
#endif
#define UninstallKey "Software\Microsoft\Windows\CurrentVersion\Uninstall\" + Id + "_is1"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"

[Setup]
; `Id` identifies the app across versions. Never change it, not even with a new name. Only a copy
; for tests is built with another one.
AppId={{#Id}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName} contributors
AppPublisherURL=https://github.com/BirdRa1n/DeskHub
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
DisableProgramGroupPage=yes
; The first page of the window, also for an update.
DisableDirPage=no
; The window says it itself, see FolderProblem.
DirExistsWarning=no
ShowLanguageDialog=no
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.18362
OutputBaseFilename={#AppName}-{#AppVersion}-setup
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#Agent}
; Without a style of Inno Setup, which would replace the colors of the window.
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; FirstInUse looks for them.
CloseApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
Autostart_en=Start with Windows, in the background
Autostart_pt=Iniciar com o Windows, em segundo plano
Autostart_es=Iniciar con Windows, en segundo plano
Autostart_de=Mit Windows im Hintergrund starten
RemoveData_en=Also delete your settings, profiles and battery history?
RemoveData_pt=Apagar também suas configurações, perfis e histórico de bateria?
RemoveData_es=¿Eliminar también tus ajustes, perfiles e historial de batería?
RemoveData_de=Auch Ihre Einstellungen, Profile und den Akkuverlauf löschen?
StillRunning_en=%1 could not be closed. Quit it from its tray icon and try again.
StillRunning_pt=Não foi possível fechar o %1. Saia dele pelo ícone da bandeja e tente de novo.
StillRunning_es=No se pudo cerrar %1. Ciérralo desde su icono de la bandeja e inténtalo de nuevo.
StillRunning_de=%1 konnte nicht geschlossen werden. Beenden Sie es über sein Symbol im Infobereich und versuchen Sie es erneut.

HelperStays_en=The service for the lights and fans inside the computer is still installed. To remove it, install {#AppName} again and turn it off in the settings.
HelperStays_pt=O serviço das luzes e ventoinhas de dentro do computador continua instalado. Para removê-lo, instale o {#AppName} de novo e desligue-o nas configurações.
HelperStays_es=El servicio de las luces y los ventiladores de dentro del ordenador sigue instalado. Para quitarlo, instala {#AppName} de nuevo y desactívalo en los ajustes.
HelperStays_de=Der Dienst für Beleuchtung und Lüfter im Computer ist noch installiert. Um ihn zu entfernen, installieren Sie {#AppName} erneut und schalten Sie ihn in den Einstellungen aus.

[Tasks]
; Asked once. Later the user decides in the tray menu, and an update does not change that.
Name: "autostart"; Description: "{cm:Autostart_en}"; Check: not IsUpdate
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
; First, because the installer needs them before the rest. The uninstaller uses them too.
Source: "{#Art}\*.png"; DestDir: "{app}\art"; Flags: ignoreversion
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

#include "window.iss"

[Code]
var
  WasRunning, Installed: Boolean;
  { Why the installation did not begin, for the first page. }
  Problem: String;
  { The buttons of the first page. }
  Autostart, Desktop, FirstLanguage: Integer;
  { The uninstaller asked in its own window, and what the user wants. }
  Asked, Confirmed, Forget: Boolean;

function IsUpdate: Boolean;
begin
  Result := RegKeyExists(HKCU, '{#UninstallKey}');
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
    Result := FmtMessage(Local('StillRunning'), ['{#AppName}'])
  else
  begin
    { Setup does not bring back what it replaced, so it only begins when it can finish. }
    Result := FirstInUse;
    if Result <> '' then
      Result := FmtMessage(Local('StillRunning'), [Result]);
  end;
  Problem := Result;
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
  begin
    Installed := True;
    { Lets the uninstaller ask in its own window instead of the messages of Inno Setup. Programs
      that remove others use QuietUninstallString, which stays silent. }
    RegWriteStringValue(HKCU, '{#UninstallKey}', 'UninstallString',
      '"' + ExpandConstant('{uninstallexe}') + '" /SILENT /ASK=1 /SPEAK=' + Language);
    { For the next version, which reads it as the language of this one. }
    if Language <> '' then
      RegWriteStringValue(HKCU, '{#UninstallKey}', 'Inno Setup: Language', Language);
  end;
  if (Step = ssPostInstall) and StartsThis('{#OldName}', Command) then
  begin
    RegWriteStringValue(HKCU, '{#RunKey}', '{#AppName}', Command);
    RegDeleteValue(HKCU, '{#RunKey}', '{#OldName}');
  end;
end;

{ ---- The window of the installer }

{ Empty when the program can be installed there. }
function FolderProblem(Folder: String): String;
var
  Found: TFindRec;
  Created, Used: Boolean;
begin
  { Another program in the folder would make updates wait for its files. }
  if not FileExists(Folder + '\{#Agent}') and FindFirst(Folder + '\*', Found) then
    try
      repeat
        Used := (Found.Name <> '.') and (Found.Name <> '..');
      until Used or not FindNext(Found);
    finally
      FindClose(Found);
    end;
  if Used then
  begin
    Result := Local('NotEmpty');
    Exit;
  end;
  Created := not DirExists(Folder);
  if not ForceDirectories(Folder) or not SaveStringToFile(Folder + '\write.test', '', False) then
    Result := Local('NotWritable');
  DeleteFile(Folder + '\write.test');
  if Created then
    RemoveDir(Folder);
end;

procedure ShowFirstPage;
var
  I: Integer;
begin
  HideAll;
  Mode := kmSweep;
  StartTick := LastTick;
  if IsUpdate then
    Say('{#AppName}', FmtMessage(Local('UpdateText'), ['{#AppVersion}']))
  else
    Say('{#AppName}', Local('Tagline'));
  if Problem <> '' then
  begin
    Words.Caption := Problem;
    Words.Font.Color := clWhite;
    Problem := '';
  end;
  Buttons[0].Show;
  for I := FirstLanguage to FirstLanguage + 3 do
    Buttons[I].Show;
  if not IsUpdate then
  begin
    Buttons[1].Show;
    ShowChoice(Autostart);
    ShowChoice(Desktop);
    FolderLabel.Show;
    FolderBox.Show;
    WizardForm.DirEdit.Show;
  end;
  WizardForm.ActiveControl := Buttons[0];
end;

procedure InstallClick(Sender: TObject);
begin
  HideAll;
  WizardForm.DirEdit.Hide;
  Say(Local('Installing'), '');
  LightKeys(0);
  { Returns when everything is done, or at once when the folder is refused. }
  WizardForm.NextButton.OnClick(WizardForm.NextButton);
  if WizardForm.CurPageID = wpSelectDir then
    ShowFirstPage;
end;

procedure FolderClick(Sender: TObject);
begin
  WizardForm.DirBrowseButton.OnClick(WizardForm.DirBrowseButton);
end;

procedure FinishClick(Sender: TObject);
begin
  WizardForm.RunList.Checked[0] := Sender = Buttons[GetArrayLength(Buttons) - 2];
  WizardForm.NextButton.OnClick(WizardForm.NextButton);
end;

procedure LanguageClick(Sender: TObject); forward;

{ Everything on it that has a text. }
procedure BuildFirstPage(WithAutostart, WithDesktop: Boolean);
var
  I: Integer;
  Code, Text: String;
  Color: TColor;
begin
  Text := 'Install';
  if IsUpdate then
    Text := 'Update';
  AddButton('main', Local(Text), 504, 240, 176, 44, 16, GROUND, @InstallClick);
  AddButton('side', Local('Change'), 552, 152, 128, 44, 14, INK, @FolderClick);
  Autostart := AddChoice(Local('Autostart'), LEFTEDGE, 212, 440, WithAutostart);
  Desktop := AddChoice(Local('Desktop'), LEFTEDGE, 246, 440, WithDesktop);
  FirstLanguage := GetArrayLength(Buttons);
  for I := 0 to 3 do
  begin
    Code := Copy('ENPTESDE', 2 * I + 1, 2);
    Color := $555A8F;
    if Lowercase(Code) = Language then
      Color := INK;
    AddButton('', Code, 528 + 40 * I, 40, 32, 28, 14, Color, @LanguageClick);
  end;
  FolderLabel.Caption := Local('Folder');
end;

{ The messages of Inno Setup itself, for rare errors, stay in the language of the start. }
procedure LanguageClick(Sender: TObject);
var
  WithAutostart, WithDesktop: Boolean;
  I: Integer;
begin
  Language := Lowercase(TBitmapButton(Sender).Caption);
  WithAutostart := Chosen(Autostart);
  WithDesktop := Chosen(Desktop);
  { The old buttons go away with the form, as one of them is still being pressed. }
  HideAll;
  SetArrayLength(Buttons, 0);
  Hovered := -1;
  BuildFirstPage(WithAutostart, WithDesktop);
  ShowFirstPage;
  for I := FirstLanguage to FirstLanguage + 3 do
    if Lowercase(Buttons[I].Caption) = Language then
      WizardForm.ActiveControl := Buttons[I];
end;

procedure InitializeWizard;
begin
  if WizardSilent then
    Exit;
  Language := ActiveLanguage;
  StartWindow(ExpandConstant('{tmp}'));
  with WizardForm do
  begin
    OuterNotebook.Hide;
    Bevel.Hide;
    { Inno Setup shows and hides them itself. Enter still presses the first one. }
    NextButton.Left := -10000;
    BackButton.Left := -10000;
    CancelButton.Left := -10000;
    NextButton.TabStop := False;
    BackButton.TabStop := False;
    CancelButton.TabStop := False;
  end;
  Dress(WizardForm);
  WizardForm.Caption := '{#AppName}';
  BuildFirstPage(True, False);
  FolderBox.Bitmap := Picture('folder');
  with WizardForm.DirEdit do
  begin
    Parent := WizardForm;
    BorderStyle := bsNone;
    AutoSize := False;
    Color := BOX;
    SetText(Font, 14, False, clWhite);
    SetBounds(Px(LEFTEDGE + 14), Px(164), Px(476), Px(22));
    BringToFront;
    TabOrder := 1;
    Hide;
  end;
end;

{ Called after the list of tasks was filled, and the choices were made on the first page. }
function ShouldSkipPage(Page: Integer): Boolean;
begin
  Result := (Page = wpSelectTasks) and not WizardSilent;
  if Result and not IsUpdate and (WizardForm.CurPageID = wpSelectDir) then
  begin
    if Chosen(Autostart) then
      WizardSelectTasks('autostart')
    else
      WizardSelectTasks('!autostart');
    if Chosen(Desktop) then
      WizardSelectTasks('desktopicon')
    else
      WizardSelectTasks('!desktopicon');
  end;
end;

function NextButtonClick(Page: Integer): Boolean;
begin
  if (Page = wpSelectDir) and not WizardSilent then
    Problem := FolderProblem(RemoveBackslashUnlessRoot(WizardForm.DirEdit.Text));
  Result := Problem = '';
end;

procedure CurPageChanged(Page: Integer);
var
  Open: Integer;
begin
  if WizardSilent then
    Exit;
  case Page of
    wpSelectDir:
      ShowFirstPage;
    { Passed by on the way, unless there is a problem. The first page shows it. }
    wpPreparing:
      if Problem <> '' then
        WizardForm.BackButton.OnClick(WizardForm.BackButton);
    wpFinished:
      begin
        LightKeys(1);
        Say(Named('Ready'), Local('ReadyText'));
        WizardForm.RunList.Checked[0] := False;
        Open := AddButton('main', Local('Open'), LEFTEDGE, 152, 176, 44, 16, GROUND, @FinishClick);
        AddButton('side', Local('Close'), LEFTEDGE + 188, 152, 128, 44, 14, INK, @FinishClick);
        WizardForm.ActiveControl := Buttons[Open];
      end;
  end;
end;

{ Nothing is lost before the installation begins, so nothing is asked. }
procedure CancelButtonClick(Page: Integer; var Cancel, Confirm: Boolean);
begin
  Confirm := Page <> wpSelectDir;
end;

{ A silent update that failed after closing the agent brings the old one back. }
procedure DeinitializeSetup;
var
  Code: Integer;
begin
  StopWindow;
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

{ ---- The window of the uninstaller }

procedure RemoveClick(Sender: TObject);
begin
  Forget := Chosen(0);
  HideAll;
  Say(Local('Removing'), '');
  if StopAgent then
  begin
    Confirmed := True;
    Host.Close;
    Exit;
  end;
  Say(Named('Remove'), FmtMessage(Local('StillRunning'), ['{#AppName}']));
  Buttons[2].Show;
  Buttons[3].Show;
end;

procedure CloseClick(Sender: TObject);
begin
  Host.Close;
end;

procedure ShowDialog(Form: TSetupForm);
begin
  Form.Caption := '{#AppName}';
  Form.ShowModal;
  Host := nil;
  Form.Free;
end;

function AskToRemove: Boolean;
var
  Form: TSetupForm;
begin
  StartWindow(ExpandConstant('{app}\art'));
  Form := CreateCustomForm(Px(WIDE), Px(TALL), True, True);
  Dress(Form);
  LightKeys(1);
  Say(Named('Remove'), Local('RemoveText'));
  AddChoice(Local('RemoveDataToo'), LEFTEDGE, 152, 640, False);
  AddButton('main', Local('RemoveNow'), LEFTEDGE, 212, 176, 44, 16, GROUND, @RemoveClick);
  Form.ActiveControl := Buttons[AddButton('side', Local('Keep'), LEFTEDGE + 188, 212, 128, 44, 14, INK, @CloseClick)];
  ShowDialog(Form);
  Result := Confirmed;
end;

procedure ShowRemoved;
var
  Form: TSetupForm;
  Text: String;
begin
  Form := CreateCustomForm(Px(WIDE), Px(TALL), True, True);
  Dress(Form);
  LightKeys(0);
  Text := 'RemovedText';
  if DirExists(ExpandConstant('{localappdata}\{#DataName}')) then
    Text := 'RemovedKept';
  Say(Named('Removed'), Local(Text));
  Form.ActiveControl := Buttons[AddButton('main', Local('Close'), LEFTEDGE, 152, 176, 44, 16, GROUND, @CloseClick)];
  ShowDialog(Form);
end;

procedure InitializeUninstallProgressForm;
begin
  if not Asked then
    Exit;
  with UninstallProgressForm do
  begin
    OuterNotebook.Hide;
    Bevel.Hide;
    BeveledLabel.Hide;
    CancelButton.Hide;
  end;
  Dress(UninstallProgressForm);
  UninstallProgressForm.Caption := '{#AppName}';
  Say(Local('Removing'), '');
  Removing := True;
end;

function InitializeUninstall: Boolean;
begin
  Asked := ExpandConstant('{param:ASK|0}') = '1';
  Language := Lowercase(ExpandConstant('{param:SPEAK}'));
  if Pos('/' + Language + '/', '/en/pt/es/de/') = 0 then
    Language := '';
  if Asked then
  begin
    Result := AskToRemove;
    Exit;
  end;
  Result := StopAgent;
  if not Result then
    SuppressibleMsgBox(FmtMessage(Local('StillRunning'), ['{#AppName}']), mbError, MB_OK, IDOK);
end;

procedure DeinitializeUninstall;
begin
  StopWindow;
end;

{ The service runs with all rights, so it never stays behind silently. Windows asks the user. }
procedure RemoveHelper;
var
  Code: Integer;
begin
  if RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\{#DataName}-helper')
    and not (Exec(ExpandConstant('{app}\hub-helper.exe'), '--uninstall', '', SW_HIDE, ewWaitUntilTerminated, Code)
      and (Code = 0)) then
    SuppressibleMsgBox(Local('HelperStays'), mbInformation, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Command: String;
begin
  if Step = usUninstall then
    RemoveHelper;
  if (Step = usDone) and Asked then
    ShowRemoved;
  if Step <> usPostUninstall then
    Exit;
  { Its form is gone. }
  Removing := False;
  Host := nil;
  { The tray menu can also have written it. }
  if StartsThis('{#AppName}', Command) then
    RegDeleteValue(HKCU, '{#RunKey}', '{#AppName}');
  if Asked then
  begin
    if Forget then
      DeleteData(ExpandConstant('{localappdata}\{#DataName}'));
  end
  { Silently, the data stays. }
  else if DirExists(ExpandConstant('{localappdata}\{#DataName}'))
    and (SuppressibleMsgBox(Local('RemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
    DeleteData(ExpandConstant('{localappdata}\{#DataName}'));
end;
