#ifndef FileVersion
  #define FileVersion AppVersion
#endif
#ifndef AppArch
  #define AppArch "x64compatible"
#endif

[Setup]
AppId=app.clashlite.desktop
SetupMutex=Local\app.clashlite.desktop.setup
AppName=Clash Lite
AppVersion={#AppVersion}
AppVerName=Clash Lite {#AppVersion}
AppPublisher=Clash Lite contributors
AppPublisherURL=https://github.com/ClashLite/Clash-Lite
AppSupportURL=https://github.com/ClashLite/Clash-Lite/issues
AppUpdatesURL=https://github.com/ClashLite/Clash-Lite/releases
DefaultDirName={localappdata}\Programs\Clash Lite
PrivilegesRequired=lowest
ArchitecturesAllowed={#AppArch}
ArchitecturesInstallIn64BitMode={#AppArch}
DisableProgramGroupPage=yes
SetupIconFile=..\icons\icon.ico
UninstallDisplayName=Clash Lite
UninstallDisplayIcon={app}\clashlite.exe
VersionInfoVersion={#FileVersion}
VersionInfoProductName=Clash Lite
VersionInfoProductVersion={#FileVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoDescription=Clash Lite Setup
VersionInfoCompany=Clash Lite contributors
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no
WizardStyle=modern
ShowLanguageDialog=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zh"; MessagesFile: "ChineseSimplified.isl"

; 与应用本体 zh-CN/en 双语一致：按系统语言自动选择，不弹选择框。en 列首作回退，
; 简体中文文件不在 Inno 默认安装中，随仓 vendoring（scripts/ChineseSimplified.isl）。
[CustomMessages]
en.LaunchAfterInstall=Launch Clash Lite after installation
en.RunningToInstall=Clash Lite is running. Exit it from the system tray first, then click Retry to continue installing.
en.RunningToUninstall=Clash Lite is running. Exit it from the system tray first, then click Retry to continue uninstalling.
en.ExitFromTrayRetry=Please exit Clash Lite from the system tray and try again.
en.OldUninstallerUnknown=Unable to verify the previous uninstaller. Uninstall Clash Lite from Windows Settings (Apps) first, then try again.
en.PreviousUninstallIncomplete=The previous version was not fully uninstalled, so setup stopped. Make sure Clash Lite has exited, then try again.
en.RestartWindowsFirst=Please restart Windows, then install the new version.
en.CreateDesktopShortcut=Create a desktop shortcut
en.DesktopShortcutFailed=The desktop shortcut could not be created. Open Clash Lite from the Start menu instead.
zh.LaunchAfterInstall=安装完成后启动 Clash Lite
zh.RunningToInstall=检测到 Clash Lite 正在运行。请先从系统托盘退出旧版，再点击「重试」继续安装。
zh.RunningToUninstall=检测到 Clash Lite 正在运行。请先从系统托盘退出旧版，再点击「重试」继续卸载。
zh.ExitFromTrayRetry=请从系统托盘退出 Clash Lite 后重试。
zh.OldUninstallerUnknown=无法确认旧版卸载程序。请先从 Windows 已安装的应用中卸载 Clash Lite，再重试。
zh.PreviousUninstallIncomplete=旧版卸载未完成，已停止安装。请确认旧版已退出后重试。
zh.RestartWindowsFirst=请重启 Windows 后再安装新版。
zh.CreateDesktopShortcut=创建桌面快捷方式
zh.DesktopShortcutFailed=无法创建桌面快捷方式，请从开始菜单打开 Clash Lite。

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Clash Lite"; Filename: "{app}\clashlite.exe"; WorkingDir: "{app}"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\clashlite.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\clashlite.exe"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\clashlite.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"

[Run]
Filename: "{app}\clashlite.exe"; WorkingDir: "{app}"; Description: "{cm:LaunchAfterInstall}"; Flags: postinstall nowait skipifsilent

[Code]
const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\app.clashlite.desktop_is1';
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  RunName = 'app.clashlite.desktop';
  SYNCHRONIZE = $00100000;

var
  DesktopBox, LaunchBox: TNewCheckBox;
  HadDesktopLink, HadLoginItem: Boolean;

function OpenEventW(dwDesiredAccess: Cardinal; bInheritHandle: LongBool; lpName: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function CloseHandle(hObject: THandle): LongBool;
  external 'CloseHandle@kernel32.dll stdcall';

function HasInstance(Name: String): Boolean;
var
  H: THandle;
begin
  H := OpenEventW(SYNCHRONIZE, False, Name);
  Result := H <> 0;
  if Result then
    CloseHandle(H);
end;

function IsClashLiteRunning: Boolean;
begin
  Result := HasInstance('Local\app.clashlite.desktop') or
            HasInstance('Local\app.clashlite.desktop.gpui');
end;

function WaitForClashLiteExit(Silent: Boolean; PromptText: String): Boolean;
begin
  Result := True;
  if Silent then
  begin
    Result := not IsClashLiteRunning;
    Exit;
  end;
  while IsClashLiteRunning do
  begin
    if MsgBox(PromptText, mbConfirmation, MB_RETRYCANCEL) = IDCANCEL then
    begin
      Result := False;
      Exit;
    end;
  end;
end;

function InitializeSetup: Boolean;
var
  I: Integer;
begin
  { The in-app updater starts setup before the host finishes network cleanup. }
  for I := 1 to 40 do
  begin
    if not IsClashLiteRunning then Break;
    Sleep(125);
  end;
  Result := WaitForClashLiteExit(WizardSilent, ExpandConstant('{cm:RunningToInstall}'));
end;

function InitializeUninstall: Boolean;
begin
  Result := WaitForClashLiteExit(UninstallSilent, ExpandConstant('{cm:RunningToUninstall}'));
end;

{ Run only after installation is confirmed. The per-user data directory is
  deliberately outside the payload and must never be an uninstall target. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  OldDir, Uninstaller, Name, LoginCommand: String;
  Code, I: Integer;
begin
  Result := '';
  if IsClashLiteRunning then
  begin
    Result := ExpandConstant('{cm:ExitFromTrayRetry}');
    Exit;
  end;
  if not RegKeyExists(HKCU, UninstallKey) then Exit;

  Result := ExpandConstant('{cm:OldUninstallerUnknown}');
  if not RegQueryStringValue(HKCU, UninstallKey, 'InstallLocation', OldDir) then Exit;
  if not RegQueryStringValue(HKCU, UninstallKey, 'UninstallString', Uninstaller) then Exit;
  Uninstaller := RemoveQuotes(Trim(Uninstaller));
  Name := Lowercase(ExtractFileName(Uninstaller));
  if (OldDir = '') or (Length(Name) <> 12) or (Copy(Name, 1, 5) <> 'unins') or
     (Copy(Name, 9, 4) <> '.exe') then Exit;
  for I := 6 to 8 do
    if Pos(Copy(Name, I, 1), '0123456789') = 0 then Exit;
  if CompareText(ExpandFileName(AddBackslash(OldDir) + Name), Uninstaller) <> 0 then Exit;
  if not FileExists(Uninstaller) or not FileExists(ChangeFileExt(Uninstaller, '.dat')) then Exit;

  { In-place upgrades use Setup's file rollback. Never uninstall the working
    payload before its replacement has been copied successfully. }
  if CompareText(AddBackslash(ExpandFileName(OldDir)), AddBackslash(ExpandConstant('{app}'))) = 0 then
  begin
    Result := '';
    Exit;
  end;

  Result := ExpandConstant('{cm:PreviousUninstallIncomplete}');
  HadLoginItem := RegQueryStringValue(HKCU, RunKey, RunName, LoginCommand) and
    ((CompareText(LoginCommand, '"' + AddBackslash(OldDir) + 'clashlite.exe"') = 0) or
     (CompareText(LoginCommand, '"' + AddBackslash(OldDir) + 'clashlite.exe"' + ' --login') = 0));
  HadDesktopLink := FileExists(ExpandConstant('{userdesktop}\Clash Lite.lnk'));
  if not ExecAsOriginalUser(Uninstaller, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /RESTARTEXITCODE=3010',
    ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Code) then Exit;
  if Code = 3010 then
  begin
    NeedsRestart := True;
    Result := ExpandConstant('{cm:RestartWindowsFirst}');
    Exit;
  end;
  if Code <> 0 then Exit;
  for I := 1 to 100 do
  begin
    if not RegKeyExists(HKCU, UninstallKey) and not FileExists(Uninstaller) then Break;
    Sleep(100);
  end;
  if RegKeyExists(HKCU, UninstallKey) or FileExists(Uninstaller) or IsClashLiteRunning then Exit;
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Link: String;
begin
  if (CurStep = ssPostInstall) and
    ((HadLoginItem and not RegValueExists(HKCU, RunKey, RunName)) or
     (RegQueryStringValue(HKCU, RunKey, RunName, Link) and
      (CompareText(Link, '"' + ExpandConstant('{app}\clashlite.exe') + '"') = 0))) then
    RegWriteStringValue(HKCU, RunKey, RunName, '"' + ExpandConstant('{app}\clashlite.exe') + '" --login');
  if (CurStep <> ssPostInstall) or not WizardSilent or not HadDesktopLink then Exit;
  Link := ExpandConstant('{userdesktop}\Clash Lite.lnk');
  if not FileExists(Link) then
    if not FileCopy(ExpandConstant('{autoprograms}\Clash Lite.lnk'), Link, True) then
      Log('Could not restore desktop shortcut.');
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
  DesktopBox := FinishOption(0, ExpandConstant('{cm:CreateDesktopShortcut}'));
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
    MsgBox(ExpandConstant('{cm:DesktopShortcutFailed}'), mbInformation, MB_OK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Link, LoginCommand: String;
  Shell, Shortcut: Variant;
begin
  if CurUninstallStep <> usUninstall then Exit;
  if RegQueryStringValue(HKCU, RunKey, RunName, LoginCommand) and
     ((CompareText(LoginCommand, '"' + ExpandConstant('{app}\clashlite.exe') + '"') = 0) or
     (CompareText(LoginCommand, '"' + ExpandConstant('{app}\clashlite.exe') + '"' + ' --login') = 0)) then
    RegDeleteValue(HKCU, RunKey, RunName);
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
