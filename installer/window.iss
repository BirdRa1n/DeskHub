; The window of the installer and of the uninstaller, in the look of the app. The keyboard shows the
; progress. Included by hub.iss, which decides what happens. Without questions nothing of this runs.

; Each language has names of its own, because the user can change it while the window is open.
[CustomMessages]
Tagline_en=Batteries, lights and fans of your desk.
Tagline_pt=Baterias, luzes e ventoinhas da sua mesa.
Tagline_es=Baterías, luces y ventiladores de tu escritorio.
Tagline_de=Akkus, Beleuchtung und Lüfter für Ihren Schreibtisch.
Folder_en=Install in
Folder_pt=Instalar em
Folder_es=Instalar en
Folder_de=Installieren in
Change_en=Change
Change_pt=Alterar
Change_es=Cambiar
Change_de=Ändern
Desktop_en=Shortcut on the desktop
Desktop_pt=Atalho na área de trabalho
Desktop_es=Acceso directo en el escritorio
Desktop_de=Verknüpfung auf dem Desktop
Install_en=Install
Install_pt=Instalar
Install_es=Instalar
Install_de=Installieren
Update_en=Update
Update_pt=Atualizar
Update_es=Actualizar
Update_de=Aktualisieren
UpdateText_en=Version %1. Your settings stay as they are.
UpdateText_pt=Versão %1. Suas configurações continuam como estão.
UpdateText_es=Versión %1. Tus ajustes se quedan como están.
UpdateText_de=Version %1. Ihre Einstellungen bleiben erhalten.
Installing_en=Installing
Installing_pt=Instalando
Installing_es=Instalando
Installing_de=Wird installiert
Ready_en=%1 is ready
Ready_pt=%1 está pronto
Ready_es=%1 está listo
Ready_de=%1 ist bereit
ReadyText_en=It stays beside the clock, also when its window is closed.
ReadyText_pt=Ele fica ao lado do relógio, mesmo com a janela fechada.
ReadyText_es=Se queda junto al reloj, incluso con la ventana cerrada.
ReadyText_de=Es bleibt neben der Uhr, auch wenn das Fenster geschlossen ist.
Open_en=Open
Open_pt=Abrir
Open_es=Abrir
Open_de=Öffnen
Close_en=Close
Close_pt=Fechar
Close_es=Cerrar
Close_de=Schließen
NotWritable_en=This folder cannot be written to. Choose another one.
NotWritable_pt=Não é possível gravar nesta pasta. Escolha outra.
NotWritable_es=No se puede escribir en esta carpeta. Elige otra.
NotWritable_de=In diesen Ordner kann nicht geschrieben werden. Wählen Sie einen anderen.
NotEmpty_en=This folder has other files. Choose an empty or a new one.
NotEmpty_pt=Esta pasta tem outros arquivos. Escolha uma vazia ou nova.
NotEmpty_es=Esta carpeta tiene otros archivos. Elige una vacía o nueva.
NotEmpty_de=Dieser Ordner enthält andere Dateien. Wählen Sie einen leeren oder neuen.
Remove_en=Remove %1?
Remove_pt=Remover o %1?
Remove_es=¿Quitar %1?
Remove_de=%1 entfernen?
RemoveText_en=Your settings stay on this computer unless you choose otherwise.
RemoveText_pt=Suas configurações ficam neste computador, a menos que você escolha o contrário.
RemoveText_es=Tus ajustes se quedan en este equipo, salvo que elijas lo contrario.
RemoveText_de=Ihre Einstellungen bleiben auf diesem Computer, wenn Sie nichts anderes wählen.
RemoveDataToo_en=Also delete settings, profiles and battery history
RemoveDataToo_pt=Apagar também configurações, perfis e histórico de bateria
RemoveDataToo_es=Eliminar también ajustes, perfiles e historial de batería
RemoveDataToo_de=Auch Einstellungen, Profile und Akkuverlauf löschen
RemoveNow_en=Remove
RemoveNow_pt=Remover
RemoveNow_es=Quitar
RemoveNow_de=Entfernen
Keep_en=Keep it
Keep_pt=Manter
Keep_es=Conservar
Keep_de=Behalten
Removing_en=Removing
Removing_pt=Removendo
Removing_es=Quitando
Removing_de=Wird entfernt
Removed_en=%1 was removed
Removed_pt=O %1 foi removido
Removed_es=%1 se ha quitado
Removed_de=%1 wurde entfernt
RemovedText_en=Thank you for trying it.
RemovedText_pt=Obrigado por experimentar.
RemovedText_es=Gracias por probarlo.
RemovedText_de=Danke fürs Ausprobieren.
RemovedKept_en=Thank you for trying it. Your settings are still on this computer.
RemovedKept_pt=Obrigado por experimentar. Suas configurações continuam neste computador.
RemovedKept_es=Gracias por probarlo. Tus ajustes siguen en este equipo.
RemovedKept_de=Danke fürs Ausprobieren. Ihre Einstellungen sind noch auf diesem Computer.

[Code]
const
  { The dark look of the app, as in scripts/installer-art.ps1, but written $BBGGRR. }
  GROUND = $16151B;
  INK = $8C9CFF;
  BOX = $20202C;
  { In units of 1/96 inch, like everything below. }
  WIDE = 720;
  TALL = 540;
  LEFTEDGE = 40;
  KEYS_WIDE = 640;
  KEYS_TOP = 304;
  SOFT = 160;

type
  TKeysMode = (kmSweep, kmProgress);
  TPlace = record
    X, Y: Integer;
  end;

var
  { The form that the window is on now, `nil` when there is none. }
  Host: TSetupForm;
  { Pixels in 100 units. }
  Percent: Integer;
  Art: String;
  Heading, Words, FolderLabel: TNewStaticText;
  FolderBox: TBitmapImage;
  { Each with its pictures without and with the pointer on it, at twice its index. }
  Buttons: array of TBitmapButton;
  Pictures: array of TBitmap;
  { Read once, as the uninstaller deletes the files before its last page. }
  Known: TStringList;
  { `en`, `pt`, `es` or `de`. }
  Language: String;
  Hovered: Integer;
  Light, Before, After, Keyboard, Frame: TBitmap;
  Mode: TKeysMode;
  { The lit part of the keyboard, in units, and where it goes. }
  LitFrom, LitTo, Goal: Extended;
  Timer, LastTick, StartTick: Longword;
  Still: Boolean;
  { The form of the uninstaller exists only while it works, and may not be read at other times. }
  Removing: Boolean;

function SetTimer(Wnd, Id, Elapse, Proc: Longword): Longword; external 'SetTimer@user32.dll stdcall';
function KillTimer(Wnd, Id: Longword): Boolean; external 'KillTimer@user32.dll stdcall';
function GetTickCount: Longword; external 'GetTickCount@kernel32.dll stdcall';
function GetDpiForSystem: Integer; external 'GetDpiForSystem@user32.dll stdcall';
function GetDC(Wnd: Longword): Longword; external 'GetDC@user32.dll stdcall';
function ReleaseDC(Wnd, DC: Longword): Integer; external 'ReleaseDC@user32.dll stdcall';
function BitBlt(DC: Longword; X, Y, W, H: Integer; Source: Longword; SourceX, SourceY: Integer;
  Operation: Longword): Boolean; external 'BitBlt@gdi32.dll stdcall';
function AlphaBlend(DC: Longword; X, Y, W, H: Integer; Source: Longword;
  SourceX, SourceY, SourceW, SourceH: Integer; Blend: Longword): Boolean;
  external 'AlphaBlend@msimg32.dll stdcall';
function GetCursorPos(var Place: TPlace): Boolean; external 'GetCursorPos@user32.dll stdcall';
function WindowFromPoint(X, Y: Integer): Longword; external 'WindowFromPoint@user32.dll stdcall';
function SystemParametersInfo(Action, Param: Longword; var Value: Integer; Flags: Longword): Boolean;
  external 'SystemParametersInfoW@user32.dll stdcall';
function DwmSetWindowAttribute(Wnd, Attribute: Longword; var Value: Integer; Size: Longword): Integer;
  external 'DwmSetWindowAttribute@dwmapi.dll stdcall delayload';

function Px(Units: Integer): Integer;
begin
  Result := Units * Percent div 100;
end;

{ A text in the language of the window. }
function Local(Message: String): String;
begin
  if Language = '' then
    Language := ActiveLanguage;
  Result := CustomMessage(Message + '_' + Language);
end;

function Named(Message: String): String;
begin
  Result := FmtMessage(Local(Message), ['{#AppName}']);
end;

function Picture(Name: String): TBitmap;
var
  Png: TPngImage;
  Index: Integer;
begin
  Index := Known.IndexOf(Name);
  if Index >= 0 then
  begin
    Result := TBitmap(Known.Objects[Index]);
    Exit;
  end;
  Index := Known.Add(Name);
  Name := IntToStr(Percent) + '-' + Name + '.png';
  if not IsUninstaller then
    ExtractTemporaryFile(Name);
  Png := TPngImage.Create;
  try
    Png.LoadFromFile(Art + '\' + Name);
    Result := TBitmap.Create;
    Result.Assign(Png);
    Known.Objects[Index] := Result;
  finally
    Png.Free;
  end;
end;

{ TCanvas.Draw is missing in the versions of Inno Setup up to 6.7.3. }
procedure Put(Target, Source: TBitmap; X, Y: Integer);
begin
  { With the transparency of the source. }
  AlphaBlend(Target.Canvas.Handle, X, Y, Source.Width, Source.Height,
    Source.Canvas.Handle, 0, 0, Source.Width, Source.Height, $01FF0000);
end;

procedure SetText(Font: TFont; Size: Integer; Bold: Boolean; Color: TColor);
begin
  if FontExists('Segoe UI Variable Text') then
    Font.Name := 'Segoe UI Variable Text'
  else
    Font.Name := 'Segoe UI';
  Font.Height := -Px(Size);
  if Bold then
    Font.Style := [fsBold]
  else
    Font.Style := [];
  Font.Color := Color;
end;

{ The lit part comes from the left: nothing at 0, everything at 1. }
procedure LightKeys(Share: Extended);
begin
  Mode := kmProgress;
  Goal := Share * (KEYS_WIDE + SOFT) - SOFT;
end;

procedure MoveLight(Passed: Longword);
var
  Step, Along: Extended;
begin
  if Mode = kmSweep then
  begin
    { One wave in 2.6 seconds and a short rest. }
    Along := ((LastTick - StartTick) mod 3200) / 2600.0;
    LitFrom := Along * (KEYS_WIDE + 2 * SOFT + 120) - 2 * SOFT - 120;
    LitTo := LitFrom + SOFT + 120;
    if Still then
    begin
      LitFrom := -SOFT;
      LitTo := KEYS_WIDE;
    end;
    Exit;
  end;
  Step := 1;
  if (Passed < 160) and not Still then
    Step := Passed / 160.0;
  LitFrom := LitFrom + (-SOFT - LitFrom) * Step;
  LitTo := LitTo + (Goal - LitTo) * Step;
end;

procedure DrawKeys;
var
  DC: Longword;
  Flow: Integer;
begin
  Flow := 0;
  if not Still then
    Flow := Px(KEYS_WIDE) - ((LastTick - StartTick) mod 6000) * Px(KEYS_WIDE) div 6000;
  Put(Frame, Light, -Flow, 0);
  { `Before` ends in its soft part, `After` begins with it. }
  Put(Frame, Before, Round(LitFrom * Percent / 100) - Px(KEYS_WIDE), 0);
  Put(Frame, After, Round(LitTo * Percent / 100), 0);
  Put(Frame, Keyboard, 0, 0);
  DC := GetDC(Host.Handle);
  BitBlt(DC, Px(LEFTEDGE), Px(KEYS_TOP), Frame.Width, Frame.Height, Frame.Canvas.Handle, 0, 0, $CC0020);
  ReleaseDC(Host.Handle, DC);
end;

procedure FollowPointer;
var
  Place: TPlace;
  Under: Longword;
  I, Found: Integer;
begin
  Found := -1;
  if GetCursorPos(Place) then
  begin
    Under := WindowFromPoint(Place.X, Place.Y);
    for I := 0 to GetArrayLength(Buttons) - 1 do
      if Buttons[I].Visible and (Longword(Buttons[I].Handle) = Under) then
        Found := I;
  end;
  if Found = Hovered then
    Exit;
  if (Hovered >= 0) and (Hovered < GetArrayLength(Buttons)) then
    Buttons[Hovered].Bitmap := Pictures[2 * Hovered];
  if Found >= 0 then
    Buttons[Found].Bitmap := Pictures[2 * Found + 1];
  Hovered := Found;
end;

procedure Tick(Wnd, Message, Id, Time: Longword);
var
  Now: Longword;
begin
  if Host = nil then
    Exit;
  Now := GetTickCount;
  if Mode = kmProgress then
  begin
    if IsUninstaller then
    begin
      if Removing then
        LightKeys(1 - UninstallProgressForm.ProgressBar.Position / (UninstallProgressForm.ProgressBar.Max * 1.0));
    end
    else if WizardForm.CurPageID = wpInstalling then
    begin
      LightKeys(WizardForm.ProgressGauge.Position / (WizardForm.ProgressGauge.Max * 1.0));
      Words.Caption := IntToStr(Round(100.0 * WizardForm.ProgressGauge.Position / WizardForm.ProgressGauge.Max)) + ' %';
    end;
  end;
  MoveLight(Now - LastTick);
  LastTick := Now;
  DrawKeys;
  FollowPointer;
end;

{ A button from pictures, with its text. Without a `Name` it is only the text. }
function AddButton(Name, Text: String; X, Y, W, H, Size: Integer; Color: TColor; Click: TNotifyEvent): Integer;
var
  I: Integer;
  Canvas, Shape: TBitmap;
begin
  Result := GetArrayLength(Buttons);
  SetArrayLength(Buttons, Result + 1);
  SetArrayLength(Pictures, 2 * Result + 2);
  for I := 0 to 1 do
  begin
    Canvas := TBitmap.Create;
    Canvas.Width := Px(W);
    Canvas.Height := Px(H);
    Canvas.Canvas.Brush.Color := GROUND;
    Canvas.Canvas.Pen.Color := GROUND;
    Canvas.Canvas.Rectangle(0, 0, Px(W), Px(H));
    if Name <> '' then
    begin
      if (I = 1) and (Name <> 'on') and (Name <> 'off') then
        Shape := Picture(Name + '-hover')
      else
        Shape := Picture(Name);
      Put(Canvas, Shape, 0, (Px(H) - Shape.Height) div 2);
    end;
    SetText(Canvas.Canvas.Font, Size, Name = 'main', Color);
    if (I = 1) and ((Name = '') or (Name = 'on') or (Name = 'off')) then
      Canvas.Canvas.Font.Color := clWhite;
    Canvas.Canvas.Brush.Style := bsClear;
    if (Name = 'on') or (Name = 'off') then
      Canvas.Canvas.TextOut(Px(30), (Px(H) - Canvas.Canvas.TextHeight(Text)) div 2, Text)
    else
      Canvas.Canvas.TextOut((Px(W) - Canvas.Canvas.TextWidth(Text)) div 2,
        (Px(H) - Canvas.Canvas.TextHeight(Text)) div 2, Text);
    Pictures[2 * Result + I] := Canvas;
  end;
  Buttons[Result] := TBitmapButton.Create(Host);
  with Buttons[Result] do
  begin
    Parent := Host;
    { The two pixels around the picture show the focus. }
    SetBounds(Px(X) - 2, Px(Y) - 2, Px(W) + 4, Px(H) + 4);
    ParentBackground := False;
    BackColor := GROUND;
    { For screen readers. }
    if Name = 'on' then
      Caption := #$2611 + ' ' + Text
    else if Name = 'off' then
      Caption := #$2610 + ' ' + Text
    else
      Caption := Text;
    Bitmap := Pictures[2 * Result];
    Cursor := crHand;
    OnClick := Click;
  end;
end;

{ The `Tag` of the first button of a choice says whether it is on. }
function Chosen(Choice: Integer): Boolean;
begin
  Result := Buttons[Choice].Tag = 1;
end;

procedure ShowChoice(Choice: Integer);
begin
  Buttons[Choice].Visible := Chosen(Choice);
  Buttons[Choice + 1].Visible := not Chosen(Choice);
end;

procedure SwitchChoice(Sender: TObject);
var
  I: Integer;
begin
  for I := 0 to GetArrayLength(Buttons) - 1 do
    if Buttons[I] = Sender then
      if Chosen(I) then
      begin
        Buttons[I].Tag := 0;
        ShowChoice(I);
        Host.ActiveControl := Buttons[I + 1];
      end
      else
      begin
        Buttons[I - 1].Tag := 1;
        ShowChoice(I - 1);
        Host.ActiveControl := Buttons[I - 1];
      end;
end;

{ Two buttons in one place: one for a choice that is on, one for off. Returns the first. }
function AddChoice(Text: String; X, Y, W: Integer; Value: Boolean): Integer;
begin
  Result := AddButton('on', Text, X, Y, W, 28, 14, INK, @SwitchChoice);
  AddButton('off', Text, X, Y, W, 28, 14, INK, @SwitchChoice);
  if Value then
    Buttons[Result].Tag := 1;
  ShowChoice(Result);
end;

function AddText(X, Y, W, Size: Integer; Bold: Boolean): TNewStaticText;
begin
  Result := TNewStaticText.Create(Host);
  with Result do
  begin
    Parent := Host;
    AutoSize := False;
    WordWrap := True;
    ShowAccelChar := False;
    Color := GROUND;
    SetText(Font, Size, Bold, INK);
    SetBounds(Px(X), Px(Y), Px(W), Px(Size * 3 div 2));
  end;
end;

procedure Say(NewHeading, NewWords: String);
begin
  Heading.Caption := NewHeading;
  Words.Caption := NewWords;
  Words.Font.Color := INK;
end;

procedure HideAll;
var
  I: Integer;
begin
  for I := 0 to GetArrayLength(Buttons) - 1 do
    Buttons[I].Hide;
  FolderLabel.Hide;
  FolderBox.Hide;
end;

{ Puts the window on a form. What the form had before is hidden by the caller. }
procedure Dress(Form: TSetupForm);
var
  Value: Integer;
begin
  Host := Form;
  Hovered := -1;
  SetArrayLength(Buttons, 0);
  Form.Color := GROUND;
  Form.ClientWidth := Px(WIDE);
  Form.ClientHeight := Px(TALL);
  { Dark, and on Windows 11 in the color of the window. Older versions refuse what they do not know. }
  try
    Value := 1;
    DwmSetWindowAttribute(Form.Handle, 20, Value, 4);
    Value := GROUND;
    DwmSetWindowAttribute(Form.Handle, 35, Value, 4);
  except
  end;
  Heading := AddText(LEFTEDGE, 36, 440, 34, True);
  Words := AddText(LEFTEDGE, 88, KEYS_WIDE, 16, False);
  Words.Height := Px(44);
  FolderLabel := AddText(LEFTEDGE, 130, KEYS_WIDE, 13, False);
  FolderBox := TBitmapImage.Create(Form);
  FolderBox.Parent := Form;
  FolderBox.SetBounds(Px(LEFTEDGE), Px(152), Px(504), Px(44));
  FolderBox.BackColor := GROUND;
  FolderLabel.Hide;
  FolderBox.Hide;
end;

procedure StartWindow(Folder: String);
var
  Dpi, Animated: Integer;
begin
  Art := Folder;
  { The largest pictures that are not larger than the screen wants. }
  Dpi := GetDpiForSystem * 100 / 96;
  Percent := 100;
  if Dpi >= 125 then Percent := 125;
  if Dpi >= 150 then Percent := 150;
  if Dpi >= 175 then Percent := 175;
  if Dpi >= 200 then Percent := 200;
  if Dpi >= 250 then Percent := 250;
  if Dpi >= 300 then Percent := 300;
  Known := TStringList.Create;
  Light := Picture('light');
  Before := Picture('before');
  After := Picture('after');
  Keyboard := Picture('keyboard');
  Picture('main');
  Picture('main-hover');
  Frame := TBitmap.Create;
  Frame.Width := Px(KEYS_WIDE);
  Frame.Height := Keyboard.Height;
  { The setting of Windows for fewer movements. }
  Animated := 1;
  SystemParametersInfo($1042, 0, Animated, 0);
  Still := Animated = 0;
  Mode := kmSweep;
  StartTick := GetTickCount;
  LastTick := StartTick;
  Timer := SetTimer(0, 0, 15, CreateCallback(@Tick));
end;

procedure StopWindow;
begin
  Host := nil;
  if Timer <> 0 then
    KillTimer(0, Timer);
  Timer := 0;
end;
