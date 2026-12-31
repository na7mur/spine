; Spine. Copyright (c) 2026 Red CodeK, part of Spine. All rights reserved.
; Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
#define Version "0.9.7"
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
; Everything Setup starts, Spine included, would inherit this Windows protection for as long as it runs, and a Spine
; that has it cannot run linked programs such as rustup's cargo.  It guards an administrator's Setup against links
; planted by others; this one runs without administrator rights, in the user's own folder.
RedirectionGuard=no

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
; Something may have started the old program again while the files were copied, and the new one would then give way to
; it.  This has to come before Spine is opened: after it, it stops the Spine that was just opened (0.9.3 and earlier).
Filename: "{app}\spine.exe"; Parameters: "--stop"; Flags: waituntilterminated runhidden; StatusMsg: "Closing the old Spine..."
Filename: "{app}\spine.exe"; Parameters: "--connect-claude"; Flags: waituntilterminated; StatusMsg: "Connecting Claude..."
; Opens Spine after a normal install; a quiet update starts it below.
Filename: "{app}\spine.exe"; Flags: nowait skipifsilent runasoriginaluser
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
  Moved: String;                 // where the program that was installed before is, while Setup works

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
  if not FileExists(Exe) then
    exit;
  // Moved, not deleted: when the new one cannot be put there (a full disk), DeinitializeSetup puts this one back.
  Moved := Aside(Exe);
  if not RenameFile(Exe, Moved) then
  begin
    Moved := '';
    if not DeleteFile(Exe) then
      Result := 'Spine could not move its old program aside. Restart the PC and run this again.';
  end;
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
  Disp, Tgt: array[0..4] of Integer;  // each bar as drawn and as it really is, 0..1000; the drawn bar chases the real one
  KeepTick, ShowOn: Boolean;          // the timer stays on for the whole install; the little show is wanted (first install)
  ShowPhase, ShowT0, ShowStuck: Integer;   // 0 not yet, 1 running, 2 over; when it began; where the bar stuck
  ShowLine, LastLine: String;
  UpdateRun, Broken: Boolean;      // Broken: the look failed to build, the plain installer carries on
  Glow: array[0..4] of TPanel;               // the soft band that sweeps inside a bar before it moves
  Chk: array[0..19] of Integer;              // where each bar rests on its way to full (hand tuned, per bar)
  PauseT: array[0..4] of Integer;            // how long each bar waits between moves, in ticks
  MState, MTicks, MFrom, MTo: Integer;       // the bar mover: 0 waiting, 1 glow sweep, 2 jump
  ShowSet, ShowBarIdx, ShowTrig, ShowTotal, PhN: Integer;   // which of the five shows, on which bar, when it starts
  PhMs, PhV0, PhV1: array[0..5] of Integer;                  // its steps: how long, the bar from, the bar to (-1 = where it stuck)
  PhLine: array[0..5] of String;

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
function GetWindowLong(Wnd: LongWord; Index: Integer): LongWord; external 'GetWindowLongW@user32.dll stdcall';
function SetWindowLong(Wnd: LongWord; Index: Integer; Value: LongWord): LongWord; external 'SetWindowLongW@user32.dll stdcall';
function IsWindowEnabled(Wnd: LongWord): LongWord; external 'IsWindowEnabled@user32.dll stdcall';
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
  if Broken then
    exit;
  W := Tracks[0].Width;
  for I := 0 to 4 do
    if Fills[I].Width <> W * Disp[I] div 1000 then
      Fills[I].Width := W * Disp[I] div 1000;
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

function Ease(K, N: Integer): Integer;      // smooth in and out, 0..1000
begin
  if K <= 0 then Result := 0
  else if K >= N then Result := 1000
  else Result := Round(1000.0 * (1.0 * K / N) * (1.0 * K / N) * (3.0 - 2.0 * K / N));     // real numbers: whole numbers would overflow
end;

function Mix(A, B: TColor; Pct: Integer): TColor;   // Pct percent of B over A
begin
  Result := (((A and $FF) * (100 - Pct) + (B and $FF) * Pct) div 100) or
            (((((A shr 8) and $FF) * (100 - Pct) + ((B shr 8) and $FF) * Pct) div 100) shl 8) or
            (((((A shr 16) and $FF) * (100 - Pct) + ((B shr 16) and $FF) * Pct) div 100) shl 16);
end;

procedure HideGlow;
var
  I: Integer;
begin
  for I := 0 to 4 do
    if Glow[I].Visible then
      Glow[I].Visible := False;
end;

// The glow: five narrow strips, each a lighter shade of the bar's own colour, side by side so the band has soft edges.
// They are small windows laid over the bar, so moving them repaints only their own area: nothing is erased or blinks.
procedure PlaceGlow(Bar, Step, Steps: Integer);
var
  I, FillW, Sw, X0, X: Integer;
begin
  Sw := ScaleX(8);
  if Step = 1 then
    for I := 0 to 4 do
      Glow[I].Color := Mix(BarColors[Bar], $FFFFFF, StrToIntDef(Copy('14,30,46,30,14', I * 3 + 1, 2), 30));
  FillW := Tracks[Bar].Width * Disp[Bar] div 1000;
  X0 := -5 * Sw + Ease(Step, Steps) * (FillW + 5 * Sw) div 1000;
  for I := 0 to 4 do
  begin
    X := X0 + I * Sw;
    if (X >= 0) and (X + Sw <= FillW) then
    begin
      Glow[I].SetBounds(Tracks[Bar].Left + X, Tracks[Bar].Top, Sw, ScaleY(BarThick));
      if not Glow[I].Visible then
        Glow[I].Visible := True;
    end else if Glow[I].Visible then
      Glow[I].Visible := False;
  end;
end;

// Which real step a line stands for: the first bar that is not full yet.
function LineFor: String;
var
  I: Integer;
begin
  if (ShowPhase = 1) and (ShowLine <> '') then
  begin
    Result := ShowLine;
    exit;
  end;
  for I := 0 to 4 do
    if Disp[I] < 1000 then
    begin
      case I of
        0: Result := 'Closing the old Spine';
        1: Result := 'Copying Spine';
        2: Result := 'Adding the Claude connector and starting Spine';
        3: Result := 'Making sure only one Spine runs';
      else
        Result := 'Finishing up';
      end;
      exit;
    end;
  Result := 'spine is smarter than you think';     // all five bars are full: the last word, left on screen
end;

procedure SetTgt(I, V: Integer);
begin
  if Broken then
    exit;
  if V > 1000 then
    V := 1000;
  if V <= Tgt[I] then
    exit;
  Tgt[I] := V;
  if not Motion then     // no animation: the bar simply shows the truth
  begin
    Disp[I] := V;
    BarDone[I] := V div 10;
    PaintBars;
    StepLabel.Caption := LineFor;
  end;
end;

// The little show, nothing but drawing.  One bar sticks, runs back, and "Spine" appears to fix itself; the line under it
// says so.  It starts when the copy bar is part way, never makes the real install wait, ends with a wink so nobody
// thinks something is wrong, and gives way at once if a real dialog (an error, "Exit Setup?") takes the window over.
procedure Phase(N, Ms, V0, V1: Integer; Line: String);
begin
  PhMs[N] := Ms; PhV0[N] := V0; PhV1[N] := V1; PhLine[N] := Line;
  PhN := N + 1;
end;

// Five small shows, each on a different bar with its own lines (lowercase, short).  Hand written, so each looks right every
// time.  Bar values are 0..1000; -1 means "where the bar stuck".  Every show lasts about 3 seconds.
procedure LoadSet(N: Integer);
var
  I: Integer;
begin
  PhN := 0;
  case N of
    1: begin ShowBarIdx := 2; ShowTrig := 400;
         Phase(0, 600, -1, -1, 'spine took control?');
         Phase(1, 450, -1, 0, 'spine is fixing the error itself!');
         Phase(2, 450, 0, 550, 'forcing fix');
         Phase(3, 450, 550, 900, 'forcing swap files');
         Phase(4, 450, 900, 1000, 'spine is smart enough');
         Phase(5, 350, 1000, 1000, 'just showing off'); end;
    2: begin ShowBarIdx := 1; ShowTrig := 780;
         Phase(0, 700, -1, -1, 'hm, that bar is slow');
         Phase(1, 600, -1, -1, 'spine noticed');
         Phase(2, 650, -1, 950, 'speeding it up');
         Phase(3, 900, 950, 1000, 'spine is smart enough'); end;
    3: begin ShowBarIdx := 3; ShowTrig := 380;
         Phase(0, 500, -1, 1000, 'wait, that wasn''t neat');
         Phase(1, 500, 1000, 0, 'spine wants a redo');
         Phase(2, 800, 0, 1000, 'much better');
         Phase(3, 900, 1000, 1000, 'spine is smart enough'); end;
    4: begin ShowBarIdx := 4; ShowTrig := 500;
         Phase(0, 500, -1, 940, 'so close');
         Phase(1, 700, 940, 950, 'spine isn''t waiting');
         Phase(2, 700, 950, 1000, 'taking over the last bit');
         Phase(3, 800, 1000, 1000, 'spine is smart enough'); end;
  else
       begin ShowBarIdx := 0; ShowTrig := 400;
         Phase(0, 400, -1, 900, 'too fast?');
         Phase(1, 600, 900, 550, 'spine is checking its own work');
         Phase(2, 700, 550, 1000, 'checked twice');
         Phase(3, 900, 1000, 1000, 'spine is smart enough'); end;
  end;
  ShowTotal := 0;
  for I := 0 to PhN - 1 do
    ShowTotal := ShowTotal + PhMs[I];
end;

function ShowBar(Ms: Integer): Integer;       // where the show's bar is drawn Ms after the show began
var
  I, T, V0, V1: Integer;
begin
  T := 0;
  Result := 1000;
  for I := 0 to PhN - 1 do
  begin
    if (Ms < T + PhMs[I]) or (I = PhN - 1) then
    begin
      ShowLine := PhLine[I];
      V0 := PhV0[I]; V1 := PhV1[I];
      if V0 < 0 then V0 := ShowStuck;
      if V1 < 0 then V1 := ShowStuck;
      if Ms >= T + PhMs[I] then
        Result := V1
      else
        Result := V0 + (V1 - V0) * Ease(Ms - T, PhMs[I]) div 1000;      // one clean motion, eased
      exit;
    end;
    T := T + PhMs[I];
  end;
end;

procedure EndShow;
begin
  ShowPhase := 2;
  ShowLine := '';
end;

procedure StepBars;
var
  I, Ms, V, Speed, Cur: Integer;
  Changed: Boolean;
  Line: String;
begin
  Speed := 120;                                  // a bar takes about 0.35 s from empty to full
  Changed := False;
  if ShowPhase = 1 then
    if IsWindowEnabled(WizardForm.Handle) = 0 then
      EndShow;                                    // a real dialog (an error, "Exit Setup?") has the window: the show stops at once
  if (ShowPhase = 0) and ShowOn and (Disp[ShowBarIdx] >= ShowTrig) and (Disp[ShowBarIdx] < 1000) then
  begin
    ShowPhase := 1;
    ShowT0 := Integer(GetTickCount);
    ShowStuck := Disp[ShowBarIdx];
    if (ShowStuck > 940) and (ShowSet = 2) then
      ShowStuck := 940;
  end;
  for I := 0 to 4 do
  begin
    V := Disp[I];
    if (ShowPhase = 1) and (I = ShowBarIdx) then
    begin
      Ms := Integer(GetTickCount) - ShowT0;
      V := ShowBar(Ms);
      if V > Tgt[I] then
        V := Tgt[I];                              // the bar never says more than what is really done
      if Ms >= ShowTotal then
      begin
        if Tgt[I] >= 1000 then
        begin
          EndShow;
          V := 1000;
        end;
      end;
    end;
    if V <> Disp[I] then
    begin
      Disp[I] := V;
      BarDone[I] := V div 10;
      Changed := True;
    end;
  end;
  // The other bars move in their own way: a rest, a glow sweep inside the filled part when a big move is coming, then a
  // jump.  Never past what is really done (Tgt), and only the first unfinished bar moves, so they fill in order.
  Cur := -1;
  for I := 4 downto 0 do
    if Disp[I] < 1000 then
      Cur := I;
  if (Cur >= 0) and not ((ShowPhase = 1) and (Cur = ShowBarIdx)) and (Tgt[Cur] > Disp[Cur]) then
  begin
    case MState of
      0: if MTicks > 0 then
           MTicks := MTicks - 1
         else
         begin
           MTo := 1000;
           for I := 3 downto 0 do
             if Chk[Cur * 4 + I] > Disp[Cur] then
               MTo := Chk[Cur * 4 + I];
           if MTo > Tgt[Cur] then
             MTo := Tgt[Cur];
           if MTo > Disp[Cur] then
           begin
             MFrom := Disp[Cur];
             MTicks := 0;
             if (MTo - MFrom >= 250) and (MFrom >= 200) then
               MState := 1
             else
               MState := 2;
           end;
         end;
      1: begin
           MTicks := MTicks + 1;
           PlaceGlow(Cur, MTicks, 7);
           if MTicks >= 7 then
           begin
             HideGlow;
             MState := 2;
             MTicks := 0;
           end;
         end;
      2: begin
           MTicks := MTicks + 1;
           Disp[Cur] := MFrom + (MTo - MFrom) * Ease(MTicks, 3) div 1000;
           BarDone[Cur] := Disp[Cur] div 10;
           Changed := True;
           if MTicks >= 3 then
           begin
             Disp[Cur] := MTo;
             MState := 0;
             if MTo >= 1000 then
               MTicks := 1
             else
               MTicks := PauseT[Cur];
           end;
         end;
    end;
  end else if MState = 1 then
  begin
    HideGlow;
    MState := 0;
  end;
  if (ShowPhase = 1) and (MState = 1) then
  begin
    HideGlow;
    MState := 0;
  end;
  if Changed then
    PaintBars;
  Line := LineFor;
  if Line <> LastLine then
  begin
    LastLine := Line;
    StepLabel.Caption := Line;
  end;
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
    if KeepTick then
    begin
      StepBars;
      Busy := True;
    end;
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
#ifdef Preview
    SaveStringToFile(ExpandConstant('{localappdata}\Temp\spine-preview-error.txt'), GetExceptionMessage + #13#10, True);
#endif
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

procedure BuildLook;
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
  // The window paints itself and everything on it off screen and shows it in one piece (WS_EX_COMPOSITED), so a picture
  // that is redrawn never shows its bare background, even when several things change in the same moment.
  SetWindowLong(WizardForm.Handle, -20, GetWindowLong(WizardForm.Handle, -20) or $02000000);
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
#ifdef Preview
  UpdateRun := FileExists(ExpandConstant('{localappdata}\Temp\SpineInstallerPreview\spine.exe'));
#else
  UpdateRun := FileExists(ExpandConstant('{localappdata}\Programs\Spine\spine.exe'));
#endif
  LastLine := '-';
  ShowSet := (Integer(GetTickCount) div 1000) mod 5 + 1;        // the clock picks one of the five
#ifdef Preview
  for I := 1 to 5 do
    if WizardParams('SHOW=' + IntToStr(I)) then
      ShowSet := I;
#endif
  LoadSet(ShowSet);
  // Where each bar rests on its way up, and how long it waits (in 42 ms ticks): by hand, so it looks right every time.
  Chk[0] := 400; Chk[1] := 1000; Chk[2] := 1000; Chk[3] := 1000;
  Chk[4] := 300; Chk[5] := 520; Chk[6] := 780; Chk[7] := 1000;
  Chk[8] := 450; Chk[9] := 1000; Chk[10] := 1000; Chk[11] := 1000;
  Chk[12] := 380; Chk[13] := 1000; Chk[14] := 1000; Chk[15] := 1000;
  Chk[16] := 500; Chk[17] := 1000; Chk[18] := 1000; Chk[19] := 1000;
  PauseT[0] := 3; PauseT[1] := 6; PauseT[2] := 3; PauseT[3] := 4; PauseT[4] := 3;
  WizardForm.ProgressGauge.Visible := False;
  for I := 0 to 4 do
  begin
    Tracks[I] := NewBarPanel(Pg, ScaleX(26), ScaleY(140) + I * ScaleY(BarThick + BarGap), W - ScaleX(60), PTrack);
    Fills[I] := NewBarPanel(Pg, ScaleX(26), ScaleY(140) + I * ScaleY(BarThick + BarGap), 0, BarColors[I]);
    Fills[I].BringToFront;
  end;
  for I := 0 to 4 do
  begin
    Glow[I] := NewBarPanel(Pg, ScaleX(26), ScaleY(140), ScaleX(8), BarColors[0]);
    Glow[I].Visible := False;
    Glow[I].BringToFront;
  end;
  PaintHead(1, -1);
end;

procedure PageLook(CurPageID: Integer);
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
    // The old Spine was closed before this page (PrepareToInstall).
    KeepTick := Motion;
    ShowOn := Motion and not UpdateRun;
    SetTgt(0, 1000);
    if Motion and (TimerId = 0) then
      TimerId := SetTimer(0, 0, 42, CreateCallback(@Tick));
  end;
end;

// Everything above is decoration.  If building it fails for any reason the window is put back as Inno made it and the
// install goes on without it.
procedure InitializeWizard;
begin
  try
    BuildLook;
  except
    Broken := True;
    Motion := False;
    try
      WizardForm.MainPanel.Visible := True;
      WizardForm.Bevel1.Visible := True;
      WizardForm.ReadyLabel.Visible := True;
      WizardForm.StatusLabel.Visible := True;
      WizardForm.FileNameLabel.Visible := True;
      WizardForm.ProgressGauge.Visible := True;
    except
    end;
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if Broken then
    exit;
  try
    PageLook(CurPageID);
  except
  end;
end;

procedure DeinitializeSetup;
begin
#ifndef Preview
  if Moved <> '' then
    if FileExists(ExpandConstant('{app}\spine.exe')) then
      DeleteFile(Moved)          // one still running (Claude's connector) stays, and goes with the next update
    else
      RenameFile(Moved, ExpandConstant('{app}\spine.exe'));
#endif
  try
    StopTick;
  except
  end;
end;

// The five bars are the five real steps: closing the old Spine, copying, the Claude connector and starting Spine,
// making sure one Spine runs, done.  A bar fills only when its step is finished.
procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
begin
  if MaxProgress <= 0 then
    exit;
  try
    SetTgt(1, Round(1000.0 * CurProgress / MaxProgress));
  except
  end;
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
  Full: Boolean;
begin
  // The last bars fill one after another, the show (if it is still going) ends, and only then does "installed" land.
  for I := 0 to 4 do
    SetTgt(I, 1000);
  for I := 1 to 700 do               // never more than 7 s, whatever happens
  begin
    Pump;
    Sleep(10);
    Full := (Disp[0] >= 1000) and (Disp[1] >= 1000) and (Disp[2] >= 1000) and (Disp[3] >= 1000) and (Disp[4] >= 1000);
    if Full and (ShowPhase <> 1) then
      break;
  end;
  KeepTick := False;
  StartHead(1, 'installed', True);
  for I := 1 to 100 do               // up to 1 s for the letters to land
  begin
    Pump;
    Sleep(10);
    if HeadFrame[1] < 0 then
      break;
  end;
  Wait(3000);                         // then the last line stays for about 3 s (Spine is already installed and starting)
#ifdef Preview
  if WizardParams('HOLD') then
    Wait(3000);
#endif
end;

procedure CurStepChanged(Step: TSetupStep);
var
  Code: Integer;
begin
  if Step <> ssPostInstall then
    exit;
  // The [Run] entries (connector, opening Spine) have finished.
  try
    SetTgt(1, 1000);
    SetTgt(2, 1000);
  except
  end;
#ifndef Preview
  // A normal install has opened Spine from [Run] by now, so nothing here may stop it; only a quiet update starts it here.
  if WizardSilent then
  begin
    ExecAsOriginalUser(ExpandConstant('{app}\spine.exe'), '--background', '', SW_HIDE, ewNoWait, Code);
    // An update that closed the window opens it again.
    if WindowWasOpen then
      ExecAsOriginalUser(ExpandConstant('{app}\spine.exe'), '', '', SW_SHOW, ewNoWait, Code);
  end;
#endif
  if Motion and not Broken then
  try
    FinishLook;
  except
  end;
end;

// Not in InitializeUninstall: that runs before Windows asks "are you sure?", and answering No must leave Spine running.
procedure EndSpine;
begin
  StopSpine;
  // Removing the program: a copy that still will not quit is ended, or its file would stay behind.
  if IsRunning then
  begin
    InstalledSpine(True);
    Sleep(500);
  end;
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
  if Step = usUninstall then
    EndSpine;
  if Step = usPostUninstall then
    RemoveProgram;
#ifdef Preview
  exit;
#endif
  if (Step = usPostUninstall) and not UninstallSilent then
    if MsgBox('Also delete your Spine run history, logs, settings and adapters?' + #13#10 + #13#10 + 'Choose No to keep them for next time. Either way, Spine forgets which folders Claude may build in.',
              mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(ExpandConstant('{localappdata}\Spine'), True, True, True);
end;
