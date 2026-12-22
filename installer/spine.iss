; Spine. Copyright (c) 2026 Red CodeK, part of Spine. All rights reserved.
; Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
#define Version "0.9.0"
#define Brand "Red CodeK"
; Preview build (ISCC /DPreview=1): another AppId and folder, a stand-in program, never stops or starts anything.
; Only for looking at the installer window.  The released installer is built without it.

[Setup]
#ifdef Preview
AppId={{7C1D9B52-6E0E-4C55-9C0B-5B1E0F6A2D99}
#else
AppId={{7C1D9B52-6E0E-4C55-9C0B-5B1E0F6A2D31}
#endif
#ifdef Preview
AppName=Spine installer preview
#else
AppName=Spine
#endif
AppVersion={#Version}
AppVerName=Spine {#Version}
AppPublisher=nazmur
AppCopyright=Copyright (c) 2026 {#Brand} and na7mur. All rights reserved.
VersionInfoCompany=nazmur
VersionInfoProductName=Spine
VersionInfoDescription=Spine Setup
VersionInfoCopyright=Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
VersionInfoProductVersion={#Version}
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
#ifdef Preview
DefaultDirName={localappdata}\Temp\SpineInstallerPreview
#else
DefaultDirName={localappdata}\Programs\Spine
#endif
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyPage=no
DisableFinishedPage=yes
#ifdef PreviewLightStyle
WizardStyle=modern
#else
WizardStyle=modern dynamic
#endif
WizardImageFile=..\assets\wizard.bmp
WizardSmallImageFile=..\assets\small.bmp
SetupIconFile=..\assets\spine.ico
UninstallDisplayIcon={app}\spine.exe
#ifdef Preview
UninstallDisplayName=Spine installer preview
#else
UninstallDisplayName=Spine by nazmur
#endif
OutputDir=..\out
#ifdef Preview
OutputBaseFilename=Spine-Setup-Preview
#else
OutputBaseFilename=Spine-Setup
#endif
#ifdef Preview
Compression=none
#else
Compression=lzma2/max
#endif
#ifndef Preview
SolidCompression=yes
#endif
ArchitecturesAllowed=x64compatible
; Nothing is ever closed by force.  Claude runs "spine.exe --mcp" as its connector and does not start it again,
; so it must live through an update: PrepareToInstall moves the old program aside and the connector runs on from
; there until Claude itself is restarted.  The window and the service are asked to quit.
CloseApplications=no
RestartApplications=no

[Messages]
; One page, one button: everything is set up and nothing is asked.
WizardReady=Spine
ReadyLabel1=by nazmur
ReadyLabel2b=Press Install. Spine starts with Windows, tells you when there is an update and connects itself to Claude if Claude is on this PC.
ButtonInstall=&Install

[Files]
#ifdef Preview
Source: "..\out\preview\spine.exe"; DestDir: "{app}"; Flags: ignoreversion
#else
Source: "..\target\release\spine.exe"; DestDir: "{app}"; Flags: ignoreversion
#endif
Source: "..\check.py"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\export_chat.py"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\slowness.py"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\update.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\examples\*"; DestDir: "{app}\examples"; Flags: ignoreversion
Source: "..\skill\*"; DestDir: "{app}\skill"; Flags: ignoreversion recursesubdirs
Source: "..\mod\*"; DestDir: "{app}\mod"; Flags: ignoreversion recursesubdirs

; Left by earlier versions.
[InstallDelete]
Type: files; Name: "{app}\spine-remove.exe"
Type: files; Name: "{app}\claude-connect.ps1"
Type: files; Name: "{app}\mcp_server.py"

[Icons]
#ifndef Preview
Name: "{userprograms}\Spine"; Filename: "{app}\spine.exe"
Name: "{userstartup}\Spine"; Filename: "{app}\spine.exe"; Parameters: "--background"
#endif

[Run]
#ifndef Preview
Filename: "{app}\spine.exe"; Parameters: "--connect-claude"; Flags: waituntilterminated; StatusMsg: "Connecting Claude..."
; Opens Spine after a normal install; updates restart it quietly below.
Filename: "{app}\spine.exe"; Flags: nowait skipifsilent
#endif

[UninstallRun]
#ifndef Preview
Filename: "{app}\spine.exe"; Parameters: "--disconnect-claude"; Flags: waituntilterminated; RunOnceId: "claude"
; The saved control token and the folders Claude may start runs in are forgotten; an update never runs this.
Filename: "{app}\spine.exe"; Parameters: "--forget-access"; Flags: waituntilterminated runhidden; RunOnceId: "access"
#endif

[UninstallDelete]
Type: filesandordirs; Name: "{app}\__pycache__"
Type: files; Name: "{app}\spine.exe*.old"
Type: files; Name: "{app}\connected.txt"

[Code]
var
  WindowWasOpen: Boolean;

// Looks for (and with Kill, ends) only the Spine that is installed here, found by its file's whole path.  Another copy of
// spine.exe, a portable one or a build on its way, has the same name and is none of the installer's business.
function InstalledSpine(Kill: Boolean): Boolean;
var
  Code: Integer;
  Script, Path, Exe: String;
begin
  Path := ExpandConstant('{tmp}\spine-installed.ps1');
  Exe := ExpandConstant('{app}\spine.exe');
  StringChangeEx(Exe, '''', '''''', True);   // a quote in the path (O'Brien) must not end the PowerShell string
  Script := '$exe = ''' + Exe + '''' + #13#10 +
    '$p = @(Get-CimInstance Win32_Process -Filter "Name=''spine.exe''" | Where-Object { $_.ExecutablePath -ieq $exe })' + #13#10;
  if Kill then
    Script := Script + '$p | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }' + #13#10;
  Script := Script + 'if ($p.Count -gt 0) { exit 0 } else { exit 1 }' + #13#10;
  Result := SaveStringToFile(Path, Script, False) and
    Exec('powershell.exe', '-NoProfile -ExecutionPolicy Bypass -File "' + Path + '"', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

function IsRunning: Boolean;
begin
  Result := InstalledSpine(False);
end;

// Asks Spine to quit.  A copy that does not is left running: the rename below still lets the install finish,
// and the new monitor starts at the next sign-in.
procedure StopSpine;
var
  Code: Integer;
  Exe: String;
  Window: HWND;
  I: Integer;
begin
#ifdef Preview
  exit;
#endif
  Exe := ExpandConstant('{app}\spine.exe');
  // The monitor first: a window closed while it still runs would count as closed by the user.
  if FileExists(Exe) then
    Exec(Exe, '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code);
  // The open window is a process of its own, and older versions do not close it on --stop.
  for I := 1 to 20 do
  begin
    Window := FindWindowByClassName('SpineWindow');
    if Window = 0 then
      break;
    // Posted, not sent: a window that has stopped answering must not hang a silent update.
    PostMessage(Window, $0010, 0, 0);
    Sleep(150);
  end;
  if not FileExists(Exe) then
    exit;
  // Give the service up to six seconds to leave.  Connectors are spine.exe too and stay, so it is the service's
  // own mark that is watched, not the program name.  A copy without one is covered by the rename below.
  for I := 1 to 30 do
  begin
    Sleep(200);
    if not CheckForMutexes('Local\SpineMonitor') then
      break;
  end;
end;

// A name no earlier copy has: a connector from two updates ago may still be running from its own.
function Aside(Exe: String): String;
var
  I: Integer;
  Stamp: String;
begin
  Stamp := Exe + '.' + GetDateTimeString('yyyymmddhhnnss', #0, #0);
  Result := Stamp + '.old';
  I := 1;
  while FileExists(Result) do
  begin
    Result := Stamp + '-' + IntToStr(I) + '.old';
    I := I + 1;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Exe: String;
begin
#ifdef Preview
  Result := '';
  exit;
#endif
  WindowWasOpen := FindWindowByWindowName('Spine') <> 0;
  StopSpine;
  // Whatever still holds it, a running program can be renamed: the install never stops on it.
  Exe := ExpandConstant('{app}\spine.exe');
  // Copies moved aside earlier go once nothing runs from them; one still in use simply stays.
  DelTree(Exe + '*.old', False, True, False);
  Result := '';
  if FileExists(Exe) and not DeleteFile(Exe) and not RenameFile(Exe, Aside(Exe)) then
    Result := 'Spine could not move its old program aside. Restart the PC and run this again.';
end;

// ---- The look of nazmur's pages, drawn inside the installer (recipe: tools\handoffs\nazmur-dither-effect.md) ----
// Text lands letter by letter through an 8x8 Bayer dither; the mark comes in the same way; the progress bars have a dithered leading edge.  Only plain drawing and one timer: nothing is unpacked or
// started.  Silent installs, a high contrast theme and Windows' "animation effects off" show the finished picture at once.
type
  TMsgBuf = record               // 48 bytes: room for a MSG on 32 and 64 bit
    A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11: Integer;
  end;
  THighContrast = record
    cbSize, dwFlags, lpszDefaultScheme: LongWord;
  end;

var
  Dark, Motion, Contrast: Boolean;
  PBg, PInk, PMute, PTrack: TColor;
  BarColors: array[0..4] of TColor;
  Tracks, Fills: array[0..4] of TPanel;
  BarDone: array[0..4] of Integer;           // how much of each logo bar is filled, 0..100
  HeadImg: array[0..1] of TBitmapImage;
  HeadBuf: array[0..1] of TBitmap;           // drawn here first, then copied across in one go
  MarkBuf: TBitmap;
  HeadText: array[0..1] of String;
  HeadKeep: array[0..1] of Integer;          // letters the new word shares with the old one: they stay, only the rest dithers in
  HeadPx: array[0..1] of Integer;
  HeadFrame: array[0..1] of Integer;         // 0..FramesHead while it plays, -1 once it has landed
  BayerTab: array[0..63] of Integer;
  MarkImg: TBitmapImage;
  MarkFrame: Integer;
  SubLabel: TNewStaticText;
  TimerId: LongWord;
  ReadyStarted, InstallStarted: Boolean;
  StepLabel: TNewStaticText;
  StepShownAt, WaitBudget: Integer;   // when the current line appeared; how much waiting is left (ms) for the whole install

const
  HeadDur = 6;            // frames one letter takes to dither in; a letter starts every 1-2 frames after the one before
  FramesMark = 16;        // 0.65 s
  CellPx = 3;
  BarThick = 14;
  BarGap = 10;

#ifdef Preview
function WizardParams(Name: String): Boolean;
begin
  Result := Pos('/' + Name, UpperCase(GetCmdTail)) > 0;
end;
#endif

function GetSysColor(Index: Integer): Integer; external 'GetSysColor@user32.dll stdcall';
function PeekMessage(var Msg: TMsgBuf; Wnd, Min, Max, Remove: LongWord): LongWord; external 'PeekMessageW@user32.dll stdcall';
function TranslateMessage(var Msg: TMsgBuf): LongWord; external 'TranslateMessage@user32.dll stdcall';
function DispatchMessage(var Msg: TMsgBuf): Integer; external 'DispatchMessageW@user32.dll stdcall';
function GetTickCount: LongWord; external 'GetTickCount@kernel32.dll stdcall';
function SetTimer(Wnd, Id, Elapse, Proc: LongWord): LongWord; external 'SetTimer@user32.dll stdcall';
function KillTimer(Wnd, Id: LongWord): LongWord; external 'KillTimer@user32.dll stdcall';
function SpiFlag(Action, Param: LongWord; var Data: Integer; Flags: LongWord): LongWord; external 'SystemParametersInfoW@user32.dll stdcall';
function SpiContrast(Action, Param: LongWord; var Data: THighContrast; Flags: LongWord): LongWord; external 'SystemParametersInfoW@user32.dll stdcall';

function Rect(L, T, R, B: Integer): TRect;
begin
  Result.Left := L; Result.Top := T; Result.Right := R; Result.Bottom := B;
end;

function Lower(A, B: Integer): Integer;
begin
  if A < B then Result := A else Result := B;
end;

function Bayer(X, Y: Integer): Integer;   // 8x8 ordered dither, 0..63 (the table is filled once, in InitLook)
begin
  Result := BayerTab[(Y mod 8) * 8 + (X mod 8)];
end;

procedure FillBayer;
var
  I: Integer;
  Rows: String;
begin
  Rows := '00,32,08,40,02,34,10,42,48,16,56,24,50,18,58,26,12,44,04,36,14,46,06,38,60,28,52,20,62,30,54,22,' +
          '03,35,11,43,01,33,09,41,51,19,59,27,49,17,57,25,15,47,07,39,13,45,05,37,63,31,55,23,61,29,53,21';
  for I := 0 to 63 do
    BayerTab[I] := StrToIntDef(Copy(Rows, I * 3 + 1, 2), 0);
end;

procedure InitLook;
var
  Light: Cardinal;
  Flag: Integer;
  HC: THighContrast;
begin
  Dark := RegQueryDWordValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Themes\Personalize', 'AppsUseLightTheme', Light) and (Light = 0);
#ifdef Preview
  if WizardParams('LIGHT') then
    Dark := False;
#endif
  // Delphi colours are written blue, green, red.
  if Dark then
  begin
    PBg := $181919; PInk := $EFF4F5; PMute := $A3AEB0; PTrack := $2E3133;
    BarColors[0] := $FFB08F; BarColors[1] := $FFB08F; BarColors[2] := $9AD76F; BarColors[3] := $4FB4E8; BarColors[4] := $4FB4E8;
  end else
  begin
    PBg := $FFFFFF; PInk := $000000; PMute := $595959; PTrack := $E9E9E9;
    BarColors[0] := $D64F1F; BarColors[1] := $D64F1F; BarColors[2] := $3E7016; BarColors[3] := $0A5785; BarColors[4] := $0A5785;
  end;
  Motion := not WizardSilent;
  Flag := 1;   // Windows: animation effects off (SPI_GETCLIENTAREAANIMATION)
  if (SpiFlag($1042, 0, Flag, 0) <> 0) and (Flag = 0) then
    Motion := False;
#ifdef Preview
  // The preview plays the animation whatever this PC says, so it can be filmed; /STILL shows the reduced-motion version.
  Motion := (not WizardSilent) and (not WizardParams('STILL'));
#endif
  HC.cbSize := 12; HC.dwFlags := 0; HC.lpszDefaultScheme := 0;
  Contrast := (SpiContrast($42, 12, HC, 0) <> 0) and ((HC.dwFlags and 1) <> 0);
  if Contrast then
  begin
    // A high contrast theme: the system's own colours and no animation.
    Motion := False;
    PBg := GetSysColor(15); PInk := GetSysColor(18); PMute := GetSysColor(18); PTrack := GetSysColor(17);
    BarColors[0] := PInk; BarColors[1] := PInk; BarColors[2] := PInk; BarColors[3] := PInk; BarColors[4] := PInk;
  end;
end;

// Each letter comes in through the dither: the whole letter is drawn and 2px cells are taken away, fewer every frame.
// A cell that has come back never goes again, and nothing is chosen by chance, so nothing blinks.
procedure PaintHead(I, Frame: Integer);
var
  C: TCanvas;
  Text, Ch: String;
  K, X, W, H, L, Stagger, Start, CX, CY, Cell: Integer;
begin
  C := HeadBuf[I].Canvas;
  C.Brush.Style := bsSolid;
  C.Brush.Color := PBg;
  C.FillRect(Rect(0, 0, HeadBuf[I].Width, HeadBuf[I].Height));
  C.Font.Name := 'Arial';
  C.Font.Style := [fsBold];
  C.Font.Height := -ScaleY(HeadPx[I]);
  C.Font.Color := PInk;
  Text := HeadText[I];
  H := HeadBuf[I].Height;
  Cell := ScaleX(2);
  Stagger := 12 div Length(Text);
  if Stagger < 1 then
    Stagger := 1;
  X := 0;
  for K := 1 to Length(Text) do
  begin
    Ch := Copy(Text, K, 1);
    W := C.TextWidth(Ch);
    L := 64;
    if Frame >= 0 then
    begin
      Start := (K - HeadKeep[I] - 1) * Stagger;
      L := ((Frame - Start) * 64) div HeadDur;
      if K <= HeadKeep[I] then
        L := 64;
      if L < 0 then L := 0;
      if L > 64 then L := 64;
    end;
    if L > 0 then
    begin
      C.Brush.Style := bsClear;
      C.TextOut(X, 0, Ch);
      C.Brush.Style := bsSolid;
      if L < 64 then
      begin
        C.Brush.Color := PBg;
        CY := 0;
        while CY < H do
        begin
          CX := X;
          while CX < X + W do
          begin
            if Bayer(CX div Cell, CY div Cell) >= L then
              C.FillRect(Rect(CX, CY, CX + Cell, CY + Cell));
            CX := CX + Cell;
          end;
          CY := CY + Cell;
        end;
      end;
    end;
    X := X + W;
  end;
  HeadImg[I].Bitmap.Assign(HeadBuf[I]);    // one copy to the screen: no half drawn picture is ever shown
  HeadImg[I].Invalidate;
end;

procedure PaintMark(Frame: Integer);      // the five logo bars, dithered in; Frame >= FramesMark is all of it
var
  I, X, Y, L, Len, Top, MarkW: Integer;
  C: TCanvas;
begin
  L := (Frame * 64) div FramesMark;
  C := MarkBuf.Canvas;
  C.Brush.Style := bsSolid;
  C.Brush.Color := PBg;
  C.FillRect(Rect(0, 0, MarkBuf.Width, MarkBuf.Height));
  MarkW := MarkBuf.Width;
  for I := 0 to 4 do
  begin
    Len := StrToIntDef(Copy('100,070,090,060,080', I * 4 + 1, 3), 100) * MarkW div 100;
    Top := I * ScaleY(BarThick + BarGap);
    C.Brush.Color := BarColors[I];
    Y := Top;
    while Y < Top + ScaleY(BarThick) do
    begin
      X := 0;
      while X < Len do
      begin
        if (Frame >= FramesMark) or (Bayer(X div CellPx, Y div CellPx) < L) then
          C.FillRect(Rect(X, Y, Lower(X + CellPx, Len), Lower(Y + CellPx, Top + ScaleY(BarThick))));
        X := X + CellPx;
      end;
      Y := Y + CellPx;
    end;
  end;
  MarkImg.Bitmap.Assign(MarkBuf);
  MarkImg.Invalidate;
end;

// The five bars are flat panels (each is a window of its own): growing one only paints the new part, so nothing is erased
// and redrawn and nothing can blink.  While files are copied the edge is a clean solid line.
function NewBarPanel(Parent: TWinControl; Left, Top, Width: Integer; Color: TColor): TPanel;
begin
  Result := TPanel.Create(WizardForm);
  Result.Parent := Parent;
  Result.BevelOuter := bvNone;
  Result.ParentBackground := False;
  Result.StyleElements := [];
  Result.Color := Color;
  Result.SetBounds(Left, Top, Width, ScaleY(BarThick));
end;

procedure PaintBars;
var
  I, W: Integer;
begin
  W := Tracks[0].Width;
  for I := 0 to 4 do
    if Fills[I].Width <> W * BarDone[I] div 100 then
      Fills[I].Width := W * BarDone[I] div 100;
end;

// Lets the window answer (move, redraw, the timer) while the installer waits: a Sleep alone would make it look frozen.
procedure Pump;
var
  Msg: TMsgBuf;
begin
  while PeekMessage(Msg, 0, 0, 0, 1) <> 0 do
  begin
    TranslateMessage(Msg);
    DispatchMessage(Msg);
  end;
end;

// One plain line for the step that is really being done.  A step that is over in no time still stays readable for a moment,
// and all such waiting together is capped at one second; a quiet install never waits and draws nothing.
procedure ShowStep(Text: String);
var
  Wait: Integer;
begin
  if not Motion then
    exit;
  if StepLabel.Caption <> '' then
  begin
    Wait := 260 - (Integer(GetTickCount) - StepShownAt);
    if Wait > WaitBudget then
      Wait := WaitBudget;
    while Wait > 0 do
    begin
      Pump;
      Sleep(10);
      Wait := Wait - 10;
      WaitBudget := WaitBudget - 10;
    end;
  end;
  StepLabel.Caption := Text;
  StepShownAt := Integer(GetTickCount);
  Pump;
end;

procedure StopTick;
begin
  if TimerId <> 0 then
  begin
    KillTimer(0, TimerId);
    TimerId := 0;
  end;
end;

function HeadLast(I: Integer): Integer;
var
  Stagger: Integer;
begin
  Stagger := 12 div Length(HeadText[I]);
  if Stagger < 1 then
    Stagger := 1;
  Result := (Length(HeadText[I]) - HeadKeep[I] - 1) * Stagger + HeadDur;
  if Result < HeadDur then
    Result := HeadDur;
end;

procedure Tick(Wnd, Msg, Id, Time: LongWord);
var
  I: Integer;
  Busy: Boolean;
begin
  Busy := False;
  try
    for I := 0 to 1 do
      if HeadFrame[I] >= 0 then
      begin
        HeadFrame[I] := HeadFrame[I] + 1;
        if HeadFrame[I] > HeadLast(I) then
          HeadFrame[I] := -1
        else
          Busy := True;
        PaintHead(I, HeadFrame[I]);
      end;
    if MarkFrame >= 0 then
    begin
      MarkFrame := MarkFrame + 1;
      PaintMark(MarkFrame);
      if MarkFrame >= FramesMark then
        MarkFrame := -1
      else
        Busy := True;
    end;
  except
    // Drawing is decoration: whatever goes wrong, the install carries on and the finished picture is drawn.
    Busy := False;
    HeadFrame[0] := -1; HeadFrame[1] := -1; MarkFrame := -1;
    try
      PaintHead(0, -1); PaintHead(1, -1); PaintMark(FramesMark);
    except
    end;
  end;
  if not Busy then
    StopTick;
end;

procedure StartHead(I: Integer; Text: String; KeepSame: Boolean);
var
  K: Integer;
begin
  HeadKeep[I] := 0;
  for K := 1 to Length(Text) do
    if KeepSame and (K <= Length(HeadText[I])) and (Copy(Text, K, 1) = Copy(HeadText[I], K, 1)) and (HeadKeep[I] = K - 1) then
      HeadKeep[I] := K;
  HeadText[I] := Text;
  if not Motion then
  begin
    HeadFrame[I] := -1;
    PaintHead(I, -1);
    exit;
  end;
  HeadFrame[I] := 0;
  PaintHead(I, 0);
  if TimerId = 0 then
    TimerId := SetTimer(0, 0, 42, CreateCallback(@Tick));
end;

function NewBuf(Width, Height: Integer): TBitmap;
begin
  Result := TBitmap.Create;
  Result.Width := Width;
  Result.Height := Height;
end;

function NewImage(Parent: TWinControl; Left, Top, Width, Height: Integer): TBitmapImage;
begin
  Result := TBitmapImage.Create(WizardForm);
  Result.Parent := Parent;
  Result.Stretch := False;
  Result.Bitmap.Width := Width;
  Result.Bitmap.Height := Height;
  Result.SetBounds(Left, Top, Width, Height);
  Result.Bitmap.Canvas.Brush.Color := PBg;
  Result.Bitmap.Canvas.FillRect(Rect(0, 0, Width, Height));
end;

procedure InitializeWizard;
var
  I, W, H: Integer;
  Pg: TNewNotebookPage;
  Bottom: Integer;
begin
  FillBayer;
  InitLook;
  MarkFrame := -1; HeadFrame[0] := -1; HeadFrame[1] := -1;
  if not Contrast then
  begin
    WizardForm.Color := PBg;
    WizardForm.InnerPage.Color := PBg;
    WizardForm.ReadyPage.Color := PBg;
    WizardForm.InstallingPage.Color := PBg;
    // Text and background of the two status lines are set outright, so they are right whatever the window theme does.
  end;
  // No header strip: the page speaks for itself.
  WizardForm.MainPanel.Visible := False;
  WizardForm.Bevel1.Visible := False;
  Bottom := WizardForm.InnerPage.Top + WizardForm.InnerPage.Height;
  WizardForm.InnerPage.SetBounds(WizardForm.InnerPage.Left, 0, WizardForm.InnerPage.Width, Bottom);
  WizardForm.ReadyMemo.Visible := False;
  WizardForm.ReadyLabel.Visible := False;
  WizardForm.PreparingMemo.Visible := False;

  // Ready page: the headline, "by nazmur", the mark and one sentence.
  Pg := WizardForm.ReadyPage;
  W := Pg.Width;
  HeadPx[0] := 48;
  HeadImg[0] := NewImage(Pg, ScaleX(24), ScaleY(28), ScaleX(300), ScaleY(64));
  HeadBuf[0] := NewBuf(ScaleX(300), ScaleY(64));
  HeadText[0] := 'spine';
  MarkImg := NewImage(Pg, W - ScaleX(128), ScaleY(30), ScaleX(100), 5 * ScaleY(BarThick) + 4 * ScaleY(BarGap));
  MarkBuf := NewBuf(ScaleX(100), 5 * ScaleY(BarThick) + 4 * ScaleY(BarGap));
  SubLabel := TNewStaticText.Create(WizardForm);
  SubLabel.Parent := Pg;
  SubLabel.AutoSize := True;
  SubLabel.Caption := 'by nazmur';
  SubLabel.Font.Name := 'Arial';
  SubLabel.Font.Size := 11;
  SubLabel.Font.Color := PMute;
  SubLabel.SetBounds(ScaleX(26), ScaleY(96), ScaleX(200), ScaleY(20));
  with TNewStaticText.Create(WizardForm) do
  begin
    Parent := Pg;
    AutoSize := False;
    WordWrap := True;
    Font.Name := 'Arial';
    Font.Size := 10;
    Font.Color := PInk;
    Caption := SetupMessage(msgReadyLabel2b);
    SetBounds(ScaleX(26), ScaleY(150), W - ScaleX(60), ScaleY(60));
  end;
  PaintHead(0, -1);
  PaintMark(FramesMark);

  // Installing page: the headline, then the five bars.
  Pg := WizardForm.InstallingPage;
  HeadPx[1] := 30;
  HeadImg[1] := NewImage(Pg, ScaleX(24), ScaleY(28), ScaleX(300), ScaleY(44));
  HeadBuf[1] := NewBuf(ScaleX(300), ScaleY(44));
  HeadText[1] := 'installing';
  // Inno's own two lines (the step and the path of the file being copied) are hidden: the path is a personal folder and
  // names spine.exe for nearly the whole copy.  The real steps are named instead (full paths stay in the setup log).
  WizardForm.StatusLabel.Visible := False;
  WizardForm.FileNameLabel.Visible := False;
  StepLabel := TNewStaticText.Create(WizardForm);
  StepLabel.Parent := Pg;
  StepLabel.AutoSize := False;
  StepLabel.StyleElements := [];
  StepLabel.Color := PBg;
  StepLabel.Font.Name := 'Arial';
  StepLabel.Font.Size := 10;
  StepLabel.Font.Color := PInk;
  StepLabel.SetBounds(ScaleX(26), ScaleY(90), W - ScaleX(60), ScaleY(22));
  StepLabel.Caption := '';
  WaitBudget := 1000;
  WizardForm.ProgressGauge.Visible := False;
  for I := 0 to 4 do
  begin
    Tracks[I] := NewBarPanel(Pg, ScaleX(26), ScaleY(140) + I * ScaleY(BarThick + BarGap), W - ScaleX(60), PTrack);
    Fills[I] := NewBarPanel(Pg, ScaleX(26), ScaleY(140) + I * ScaleY(BarThick + BarGap), 0, BarColors[I]);
    Fills[I].BringToFront;
  end;
  PaintHead(1, -1);
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpReady) and not ReadyStarted then
  begin
    ReadyStarted := True;
    // The picture is hidden until its own animation draws it.
    if Motion then
    begin
      MarkFrame := 0;
      PaintMark(0);
      if TimerId = 0 then
        TimerId := SetTimer(0, 0, 42, CreateCallback(@Tick));
    end;
    StartHead(0, 'spine', False);
  end;
  if (CurPageID = wpInstalling) and not InstallStarted then
  begin
    InstallStarted := True;
    StartHead(1, 'installing', False);
    BarDone[0] := 100;      // the old Spine was closed before this page (PrepareToInstall)
    PaintBars;
    ShowStep('Closing the old Spine');
  end;
end;

procedure DeinitializeSetup;
begin
  StopTick;
end;

// The five bars are the five real steps: closing the old Spine, copying, the Claude connector and starting Spine,
// making sure one Spine runs, done.  A bar fills only when its step is finished.
procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
begin
  if MaxProgress <= 0 then
    exit;
  BarDone[1] := Round(100.0 * CurProgress / MaxProgress);
  if BarDone[1] > 100 then
    BarDone[1] := 100;
  PaintBars;
  if CurProgress >= MaxProgress then
    ShowStep('Adding the Claude connector and starting Spine');   // the [Run] entries are next
end;

// Put it back the way it was: running in the background.
// Waits without freezing the window.
procedure Wait(Ms: Integer);
var
  I: Integer;
begin
  for I := 1 to Ms div 10 do
  begin
    if Motion then
      Pump;
    Sleep(10);
  end;
end;

// The last moment: every bar full, "installed" lands letter by letter and stays for a beat.  It only holds the installer
// window (Spine has already been opened by [Run]), and never a quiet install.
procedure FinishLook;
var
  I: Integer;
begin
  BarDone[3] := 100; BarDone[4] := 100;
  PaintBars;
  ShowStep('Done');
  StartHead(1, 'installed', True);
  for I := 1 to 100 do               // up to 1 s for the letters to land
  begin
    Pump;
    Sleep(10);
    if HeadFrame[1] < 0 then
      break;
  end;
  Wait(350);                          // then a beat to read it
#ifdef Preview
  if WizardParams('HOLD') then
    Wait(3000);
#endif
end;

procedure CurStepChanged(Step: TSetupStep);
var
  Code: Integer;
begin
  if Step = ssInstall then
    ShowStep('Copying Spine');
  if Step <> ssPostInstall then
    exit;
  // The [Run] entries (connector, opening Spine) have finished.
  BarDone[1] := 100; BarDone[2] := 100;
  PaintBars;
  ShowStep('Making sure only one Spine runs');
#ifndef Preview
  // Something may have started the old program again while the files were copied; the new one would
  // then give way to it.  The new program stops whatever answers before it starts.
  Exec(ExpandConstant('{app}\spine.exe'), '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Wait(800);
  // A normal install opens Spine from [Run]; only a quiet update starts it here.
  if WizardSilent then
  begin
    Exec(ExpandConstant('{app}\spine.exe'), '--background', '', SW_HIDE, ewNoWait, Code);
    // An update that closed the window opens it again.
    if WindowWasOpen then
      Exec(ExpandConstant('{app}\spine.exe'), '', '', SW_SHOW, ewNoWait, Code);
  end;
#endif
  if Motion then
    FinishLook;
end;

function InitializeUninstall: Boolean;
var
  Code: Integer;
begin
  StopSpine;
  // Removing the program: a copy that still will not quit is ended, or its file would stay behind.
  if IsRunning then
  begin
    InstalledSpine(True);
    Sleep(500);
  end;
  Result := True;
end;

// The Claude connector is this same program, and Claude may start it again while it is being removed.
procedure RemoveProgram;
var
  Code, I: Integer;
  Exe: String;
begin
  Exe := ExpandConstant('{app}\spine.exe');
  for I := 1 to 20 do
  begin
    if not FileExists(Exe) or DeleteFile(Exe) then
      break;
    InstalledSpine(True);
    Sleep(300);
  end;
  DelTree(Exe + '*.old', False, True, False);
  RemoveDir(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usPostUninstall then
    RemoveProgram;
#ifdef Preview
  exit;
#endif
  if (Step = usPostUninstall) and not UninstallSilent then
    if MsgBox('Also delete your Spine run history, logs and settings?' + #13#10 + #13#10 + 'Choose No to keep them for next time. Either way, Spine forgets which folders Claude may build in.',
              mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(ExpandConstant('{localappdata}\Spine'), True, True, True);
end;
