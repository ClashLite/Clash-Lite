#ifndef AppArch
  #define AppArch "x64compatible"
#endif

[Setup]
AppId=app.clashlite.desktop
AppName=Clash Lite
AppVersion={#AppVersion}
AppVerName=Clash Lite {#AppVersion}
AppPublisher=Clash Lite contributors
AppPublisherURL=https://github.com/ershisiqiaomingyue/Clash-Lite
AppSupportURL=https://github.com/ershisiqiaomingyue/Clash-Lite/issues
AppUpdatesURL=https://github.com/ershisiqiaomingyue/Clash-Lite/releases
DefaultDirName={localappdata}\Programs\Clash Lite
PrivilegesRequired=lowest
ArchitecturesAllowed={#AppArch}
ArchitecturesInstallIn64BitMode={#AppArch}
DisableProgramGroupPage=yes
SetupIconFile=..\assets\icon.ico
UninstallDisplayName=Clash Lite
UninstallDisplayIcon={app}\clashlite.exe
VersionInfoVersion={#AppVersion}
VersionInfoProductName=Clash Lite
VersionInfoProductVersion={#AppVersion}
VersionInfoDescription=Clash Lite Setup
VersionInfoCompany=Clash Lite contributors
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no
WizardStyle=modern

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Clash Lite"; Filename: "{app}\clashlite.exe"; WorkingDir: "{app}"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\clashlite.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\clashlite.exe"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\clashlite.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"

[Run]
Filename: "{app}\clashlite.exe"; WorkingDir: "{app}"; Description: "安装完成后启动 Clash Lite"; Flags: postinstall nowait skipifsilent

[Code]
const
  SYNCHRONIZE = $00100000;

var
  DesktopBox, LaunchBox: TNewCheckBox;

function OpenEventW(dwDesiredAccess: Cardinal; bInheritHandle: LongBool; lpName: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function CloseHandle(hObject: THandle): LongBool;
  external 'CloseHandle@kernel32.dll stdcall';

function IsClashLiteRunning: Boolean;
var
  H: THandle;
begin
  H := OpenEventW(SYNCHRONIZE, False, 'Local\app.clashlite.desktop.gpui');
  Result := H <> 0;
  if Result then
    CloseHandle(H);
end;

function WaitForClashLiteExit(Silent: Boolean; ActionText: String): Boolean;
begin
  Result := True;
  if Silent then Exit;
  while IsClashLiteRunning do
  begin
    if MsgBox('检测到 Clash Lite 正在运行。请先从系统托盘退出旧版，再点击「重试」继续' + ActionText + '。',
      mbConfirmation, MB_RETRYCANCEL) = IDCANCEL then
    begin
      Result := False;
      Exit;
    end;
  end;
end;

function InitializeSetup: Boolean;
begin
  Result := WaitForClashLiteExit(WizardSilent, '安装');
end;

function InitializeUninstall: Boolean;
begin
  Result := WaitForClashLiteExit(UninstallSilent, '卸载');
end;

function FinishOption(Row: Integer; Caption: String): TNewCheckBox;
var
  RowHeight: Integer;
begin
  RowHeight := ScaleY(24);
  Result := TNewCheckBox.Create(WizardForm);
  Result.Parent := WizardForm.RunList.Parent;
  Result.SetBounds(WizardForm.RunList.Left, WizardForm.RunList.Top + Row * RowHeight,
    WizardForm.RunList.Width, RowHeight);
  Result.Caption := Caption;
  Result.Checked := True;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID <> wpFinished) or WizardSilent or Assigned(DesktopBox) then Exit;
  if not WizardForm.RunList.Visible then Exit;

  { Use identical DPI-aware controls for both rows. Inno still runs the [Run] action. }
  WizardForm.RunList.Visible := False;
  DesktopBox := FinishOption(0, '创建桌面快捷方式');
  LaunchBox := FinishOption(1, WizardForm.RunList.Items[0]);
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Link: String;
begin
  Result := True;
  if CurPageID <> wpFinished then Exit;
  if not Assigned(DesktopBox) then Exit;
  WizardForm.RunList.Checked[0] := LaunchBox.Checked;
  if not DesktopBox.Checked then Exit;
  Link := ExpandConstant('{userdesktop}\Clash Lite.lnk');
  if FileExists(Link) then Exit;
  if not FileCopy(ExpandConstant('{autoprograms}\Clash Lite.lnk'), Link, True) then
    MsgBox('无法创建桌面快捷方式，请从开始菜单打开 Clash Lite。', mbInformation, MB_OK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Link: String;
  Shell, Shortcut: Variant;
begin
  if CurUninstallStep <> usUninstall then Exit;
  Link := ExpandConstant('{userdesktop}\Clash Lite.lnk');
  if not FileExists(Link) then Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Shortcut := Shell.CreateShortcut(Link);
    if CompareText(Shortcut.TargetPath, ExpandConstant('{app}\clashlite.exe')) = 0 then
      DeleteFile(Link);
  except
    Log('Could not verify desktop shortcut. Leaving it in place.');
  end;
end;
