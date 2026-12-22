; Spine. Copyright (c) 2026 Red CodeK, part of Spine. All rights reserved.
; Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
#define Version "0.9.0"
#define Brand "Red CodeK"

[Setup]
AppId={{7C1D9B52-6E0E-4C55-9C0B-5B1E0F6A2D31}
AppName=Spine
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
DefaultDirName={localappdata}\Programs\Spine
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyPage=no
DisableFinishedPage=yes
WizardStyle=modern dark
WizardImageFile=..\assets\wizard.bmp
WizardSmallImageFile=..\assets\small.bmp
SetupIconFile=..\assets\spine.ico
UninstallDisplayIcon={app}\spine.exe
UninstallDisplayName=Spine by nazmur
OutputDir=..\out
OutputBaseFilename=Spine-Setup
Compression=lzma2/max
SolidCompression=yes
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
Source: "..\target\release\spine.exe"; DestDir: "{app}"; Flags: ignoreversion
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
Name: "{userprograms}\Spine"; Filename: "{app}\spine.exe"
Name: "{userstartup}\Spine"; Filename: "{app}\spine.exe"; Parameters: "--background"

[Run]
Filename: "{app}\spine.exe"; Parameters: "--connect-claude"; Flags: waituntilterminated; StatusMsg: "Connecting Claude..."
; Opens Spine after a normal install; updates restart it quietly below.
Filename: "{app}\spine.exe"; Flags: nowait skipifsilent

[UninstallRun]
Filename: "{app}\spine.exe"; Parameters: "--disconnect-claude"; Flags: waituntilterminated; RunOnceId: "claude"
; The saved control token and the folders Claude may start runs in are forgotten; an update never runs this.
Filename: "{app}\spine.exe"; Parameters: "--forget-access"; Flags: waituntilterminated runhidden; RunOnceId: "access"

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

// The logo's five bars, which fill one after another while the files are copied.
var
  Bars: array[0..4] of TPanel;
  Tracks: array[0..4] of TPanel;

function NewPanel(Left, Top, Width: Integer; Color: TColor): TPanel;
begin
  Result := TPanel.Create(WizardForm);
  Result.Parent := WizardForm.InstallingPage;
  Result.BevelOuter := bvNone;
  Result.ParentBackground := False;
  Result.StyleElements := [];
  Result.Color := Color;
  Result.SetBounds(Left, Top, Width, ScaleY(14));
end;

procedure InitializeWizard;
var
  I, Top, Wide: Integer;
  Colors: array[0..4] of TColor;
begin
  // Delphi colours are written blue, green, red.
  Colors[0] := $FF8C5B;
  Colors[1] := $FF8C5B;
  Colors[2] := $7AC243;
  Colors[3] := $4AB6F0;
  Colors[4] := $4AB6F0;
  WizardForm.ProgressGauge.Visible := False;
  Top := WizardForm.ProgressGauge.Top;
  Wide := WizardForm.ProgressGauge.Width;
  for I := 0 to 4 do
  begin
    Tracks[I] := NewPanel(WizardForm.ProgressGauge.Left, Top + I * ScaleY(24), Wide, $2F2521);
    Bars[I] := NewPanel(WizardForm.ProgressGauge.Left, Top + I * ScaleY(24), 0, Colors[I]);
    Bars[I].BringToFront;
  end;
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
var
  I, Part, Done: Integer;
begin
  if MaxProgress <= 0 then
    exit;
  // 500 steps over the whole copy, 100 to a bar.
  Done := Round(500.0 * CurProgress / MaxProgress);
  for I := 0 to 4 do
  begin
    Part := Done - I * 100;
    if Part < 0 then
      Part := 0;
    if Part > 100 then
      Part := 100;
    Bars[I].Width := Tracks[I].Width * Part div 100;
  end;
end;

// Put it back the way it was: running in the background.
procedure CurStepChanged(Step: TSetupStep);
var
  Code: Integer;
begin
  if Step <> ssPostInstall then
    exit;
  // Something may have started the old program again while the files were copied; the new one would
  // then give way to it.  The new program stops whatever answers before it starts.
  Exec(ExpandConstant('{app}\spine.exe'), '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(800);
  // A normal install opens Spine from [Run]; only a quiet update starts it here.
  if WizardSilent then
  begin
    Exec(ExpandConstant('{app}\spine.exe'), '--background', '', SW_HIDE, ewNoWait, Code);
    // An update that closed the window opens it again.
    if WindowWasOpen then
      Exec(ExpandConstant('{app}\spine.exe'), '', '', SW_SHOW, ewNoWait, Code);
  end;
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
  if (Step = usPostUninstall) and not UninstallSilent then
    if MsgBox('Also delete your Spine run history, logs and settings?' + #13#10 + #13#10 + 'Choose No to keep them for next time. Either way, Spine forgets which folders Claude may build in.',
              mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(ExpandConstant('{localappdata}\Spine'), True, True, True);
end;
