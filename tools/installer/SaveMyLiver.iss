; Standard Windows Inno Setup 6 installer for SaveMyLiver (护肝酱)
#ifndef AppVersion
  #define AppVersion "0.1.3"
#endif
#ifndef StageDir
  #error StageDir must be defined via /DStageDir=...
#endif
#ifndef OutputDir
  #error OutputDir must be defined via /DOutputDir=...
#endif
#ifndef RepoRoot
  #error RepoRoot must be defined via /DRepoRoot=...
#endif

[Setup]
AppId={{8E9B3C7A-4F52-4D1E-9B6A-2F4D8C1E7A30}}
AppName=护肝酱 (SaveMyLiver)
AppVersion={#AppVersion}
AppVerName=护肝酱 (SaveMyLiver) {#AppVersion}
AppPublisher=SaveMyLiver
AppPublisherURL=https://gitee.com/savemyliver/SaveMyLiver
DefaultDirName={localappdata}\SaveMyLiver
DefaultGroupName=护肝酱 (SaveMyLiver)
DisableProgramGroupPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
SetupIconFile={#RepoRoot}\docs\assets\savemyliver.ico
UninstallDisplayIcon={app}\savemyliver.exe
UninstallDisplayName=护肝酱 (SaveMyLiver)
CreateUninstallRegKey=not IsSkipReg
OutputDir={#OutputDir}
OutputBaseFilename=SaveMyLiver-Setup
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes
DirExistsWarning=no

[Languages]
Name: "zhcn"; MessagesFile: "compiler:Default.isl,ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式（护肝酱）"; GroupDescription: "快捷方式："

[Files]
Source: "{#StageDir}\savemyliver.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\*.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\INSTALL.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\THIRD-PARTY-ICONS.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\Install-PI.cmd"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\docs\*"; DestDir: "{app}\docs"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\examples\*"; DestDir: "{app}\examples"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\community\*"; DestDir: "{app}\community"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\.agents\*"; DestDir: "{app}\.agents"; Flags: ignoreversion recursesubdirs createallsubdirs
; Sample packs and user-editable PI project config are preserved across upgrades and uninstall.
Source: "{#StageDir}\event_packs\*"; DestDir: "{app}\event_packs"; Flags: onlyifdoesntexist uninsneveruninstall recursesubdirs createallsubdirs
Source: "{#StageDir}\.pi\mcp.json"; DestDir: "{app}\.pi"; Flags: onlyifdoesntexist uninsneveruninstall
; Used for target process and update checks.
Source: "yomori-helper.ps1"; Flags: dontcopy

[Icons]
Name: "{group}\护肝酱 SaveMyLiver"; Filename: "{app}\savemyliver.exe"; Parameters: "gui"; WorkingDir: "{app}"; IconFilename: "{app}\savemyliver.exe"; Comment: "护肝酱 · SaveMyLiver 主管理器"; AppUserModelID: "SaveMyLiver.App"
Name: "{group}\护肝酱 桌宠"; Filename: "{app}\savemyliver.exe"; Parameters: "pet"; WorkingDir: "{app}"; IconFilename: "{app}\savemyliver.exe"; Comment: "护肝酱 · SaveMyLiver 桌面宠物"; AppUserModelID: "SaveMyLiver.App"
Name: "{group}\卸载 护肝酱 SaveMyLiver"; Filename: "{uninstallexe}"; Comment: "卸载 护肝酱 (SaveMyLiver)"
Name: "{autodesktop}\护肝酱"; Filename: "{app}\savemyliver.exe"; Parameters: "gui"; WorkingDir: "{app}"; IconFilename: "{app}\savemyliver.exe"; Comment: "护肝酱 · SaveMyLiver"; AppUserModelID: "SaveMyLiver.App"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\savemyliver.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\savemyliver.exe"; Flags: uninsdeletekey; Check: not IsSkipReg
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\savemyliver.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"; Flags: uninsdeletekey; Check: not IsSkipReg

[Run]
Filename: "{app}\savemyliver.exe"; Parameters: "gui"; Description: "立即启动护肝酱主管理器"; Flags: nowait postinstall skipifsilent

[Code]
var
  McpInstallFailed: Boolean;
function IsSkipReg: Boolean;
begin
  Result := ExpandConstant('{param:SKIPREG|0}') = '1';
end;

function IsSmlUpdate: Boolean;
begin
  Result := ExpandConstant('{param:SMLUPDATE|0}') = '1';
end;



function PowerShellExe: string;
begin
  Result := ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe');
end;

function RunHiddenPowerShell(const ScriptPath, ExtraArgs: string; var ExitCode: Integer): Boolean;
var
  Params: string;
begin
  Params := '-NoProfile -ExecutionPolicy Bypass -File "' + ScriptPath + '" ' + ExtraArgs;
  Result := Exec(PowerShellExe, Params, '', SW_HIDE, ewWaitUntilTerminated, ExitCode);
end;



function StopRunningTargetExe: String;
var
  TargetExe, HelperPath, Args: string;
  ExitCode, ErrorCode: Integer;
begin
  Result := '';
  TargetExe := ExpandConstant('{app}\savemyliver.exe');
  if not FileExists(TargetExe) then
    Exit;

  HelperPath := ExpandConstant('{tmp}\yomori-helper.ps1');
  ExtractTemporaryFile('yomori-helper.ps1');
  if IsSmlUpdate then
  begin
    Args := '-Action CheckIdle -TargetExe "' + TargetExe + '"';
    if ExpandConstant('{param:SMLMANUAL|0}') = '1' then
      Args := Args + ' -PreserveHistory';
    if (not RunHiddenPowerShell(HelperPath, Args, ExitCode)) or (ExitCode <> 0) then
      Result := '护肝酱仍在使用中，已推迟更新。';
    Exit;
  end;
  Args := '-Action StopRunning -TargetExe "' + TargetExe + '"';

  if RunHiddenPowerShell(HelperPath, Args, ExitCode) and (ExitCode = 0) then
    Exit;

  if ExitCode = 5 then
  begin
    if WizardSilent then
    begin
      Result := '目标目录中的 savemyliver.exe 正以更高权限运行，静默模式无法请求 UAC 关闭它。';
      Exit;
    end;

    if SuppressibleMsgBox(
      '检测到目标目录中的旧版护肝酱正在以管理员权限运行，需要关闭后才能替换程序文件。'#13#10#13#10 +
      '是否请求管理员权限（UAC）自动关闭旧版护肝酱并继续安装？',
      mbConfirmation, MB_YESNO, IDYES
    ) <> IDYES then
    begin
      Result := '请先手动关闭正在运行的护肝酱窗口，然后再重试安装。';
      Exit;
    end;

    if ShellExec(
      'runas',
      PowerShellExe,
      '-NoProfile -ExecutionPolicy Bypass -File "' + HelperPath + '" ' + Args,
      '',
      SW_HIDE,
      ewWaitUntilTerminated,
      ErrorCode
    ) then
    begin
      if RunHiddenPowerShell(HelperPath, Args, ExitCode) and (ExitCode = 0) then
        Exit;
    end;

    Result := '未能关闭正在运行的旧版护肝酱（可能取消了管理员授权）。请先关闭旧版窗口后再重试安装。';
    Exit;
  end;

  Result := '无法检查或关闭正在运行的旧版护肝酱，请先手动关闭后再重试安装。';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := StopRunningTargetExe;
end;

procedure CleanupLegacyCustomInstallerArtifacts;
var
  LegacyMenuDir: string;
  OldLocation: string;
begin
  if not IsSkipReg then
  begin
    if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\SaveMyLiver', 'InstallLocation', OldLocation) then
    begin
      if CompareText(RemoveBackslashUnlessRoot(OldLocation), RemoveBackslashUnlessRoot(ExpandConstant('{app}'))) = 0 then
        RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\SaveMyLiver');
    end;
  end;

  DeleteFile(ExpandConstant('{app}\uninstall.ps1'));
  DeleteFile(ExpandConstant('{app}\Uninstall-SaveMyLiver.cmd'));
  DeleteFile(ExpandConstant('{app}\installer-manifest.json'));

  if not IsSkipReg then
  begin
    LegacyMenuDir := ExpandConstant('{autoprograms}\SaveMyLiver');
    if DirExists(LegacyMenuDir) then
    begin
      DeleteFile(LegacyMenuDir + '\SaveMyLiver.lnk');
      DeleteFile(LegacyMenuDir + '\Uninstall SaveMyLiver.lnk');
      DeleteFile(LegacyMenuDir + '\SaveMyLiver.cmd');
      DeleteFile(LegacyMenuDir + '\Uninstall SaveMyLiver.cmd');
      DeleteFile(LegacyMenuDir + '\护肝酱 SaveMyLiver.lnk');
      DeleteFile(LegacyMenuDir + '\护肝酱 桌宠.lnk');
      DeleteFile(LegacyMenuDir + '\卸载 护肝酱 SaveMyLiver.lnk');
      RemoveDir(LegacyMenuDir);
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ExitCode: Integer;
begin
  if CurStep = ssPostInstall then
  begin
    CleanupLegacyCustomInstallerArtifacts;


    McpInstallFailed := False;
    if IsSmlUpdate then
      Exit;
    if (not Exec(ExpandConstant('{app}\savemyliver.exe'), 'install', ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, ExitCode)) or (ExitCode <> 0) then
    begin
      McpInstallFailed := True;
      Log(Format('MCP registration exited with code %d', [ExitCode]));
      if not WizardSilent then
        MsgBox('护肝酱程序文件已安装，但自动注册本地 MCP 宿主配置失败（可能存在格式损坏的 mcp.json）。修复配置后可运行 savemyliver.exe install。', mbInformation, MB_OK);
    end;
  end;
end;

function GetCustomSetupExitCode: Integer;
begin
  if McpInstallFailed then
    Result := 2
  else
    Result := 0;
end;
