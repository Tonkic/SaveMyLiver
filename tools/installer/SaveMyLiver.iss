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
Name: "nativeautomationicon"; Description: "在开始菜单创建“分身自动化授权”快捷方式（仅在原生分身内手动打开）"; GroupDescription: "快捷方式："; Flags: unchecked
Name: "yomori"; Description: "下载并安装 Yomori 2.6.5 绿色版（自动测速 Gitee / GitHub，校验 SHA-256）"; GroupDescription: "可选组件（多开或一键每日需要，原生单开无需安装）："; Flags: unchecked checkedonce; Check: ShouldShowYomoriTask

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
; Also used for target process and update checks, independently of Yomori import.
Source: "yomori-helper.ps1"; Flags: dontcopy

[Icons]
Name: "{group}\护肝酱 SaveMyLiver"; Filename: "{app}\savemyliver.exe"; Parameters: "gui"; WorkingDir: "{app}"; IconFilename: "{app}\savemyliver.exe"; Comment: "护肝酱 · SaveMyLiver 主管理器"; AppUserModelID: "SaveMyLiver.App"
Name: "{group}\护肝酱 桌宠"; Filename: "{app}\savemyliver.exe"; Parameters: "pet"; WorkingDir: "{app}"; IconFilename: "{app}\savemyliver.exe"; Comment: "护肝酱 · SaveMyLiver 桌面宠物"; AppUserModelID: "SaveMyLiver.App"
Name: "{group}\护肝酱 分身自动化授权"; Filename: "{app}\savemyliver.exe"; Parameters: "native-automation-agent"; WorkingDir: "{app}"; Comment: "仅在 Windows 原生分身内打开，按提示逐项授权"; Tasks: nativeautomationicon
Name: "{group}\卸载 护肝酱 SaveMyLiver"; Filename: "{uninstallexe}"; Comment: "卸载 护肝酱 (SaveMyLiver)"
Name: "{autodesktop}\护肝酱"; Filename: "{app}\savemyliver.exe"; Parameters: "gui"; WorkingDir: "{app}"; IconFilename: "{app}\savemyliver.exe"; Comment: "护肝酱 · SaveMyLiver"; AppUserModelID: "SaveMyLiver.App"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\savemyliver.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\savemyliver.exe"; Flags: uninsdeletekey; Check: not IsSkipReg
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\savemyliver.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"; Flags: uninsdeletekey; Check: not IsSkipReg

[Run]
Filename: "{app}\savemyliver.exe"; Parameters: "gui"; Description: "立即启动护肝酱主管理器"; Flags: nowait postinstall skipifsilent

[Code]
const
  YOMORI_VERSION = '2.6.5';
  YOMORI_SHA256 = '9ddff66f2d38a7d544a40f6b5955eef31fcb406a41265ec235aa8e5842875d4d';
  YOMORI_GITEE_URL = 'https://gitee.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip';
  YOMORI_GITHUB_URL = 'https://github.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip';

var
  DownloadPage: TDownloadWizardPage;
  VerifiedYomoriZip: string;
  YomoriStageError: string;
  McpInstallFailed: Boolean;

function IsSkipReg: Boolean;
begin
  Result := ExpandConstant('{param:SKIPREG|0}') = '1';
end;

function IsSmlUpdate: Boolean;
begin
  Result := ExpandConstant('{param:SMLUPDATE|0}') = '1';
end;

function SilentYomoriRequested: Boolean;
var
  I: Integer;
  Arg: string;
begin
  Result := Trim(ExpandConstant('{param:YOMORIPACKAGE|}')) <> '';
  for I := 1 to ParamCount do
  begin
    Arg := UpperCase(ParamStr(I));
    if (Arg = '/INSTALLYOMORI') or (Arg = '/INSTALLYOMORI=1') then
      Result := True
    else if Pos('/INSTALLYOMORI=', Arg) = 1 then
    begin
      { An explicit opt-out or invalid value overrides even a package path. }
      Result := False;
      Exit;
    end;
  end;
end;

function GetYomoriDestDir: string;
var
  CustomDir: string;
begin
  CustomDir := Trim(ExpandConstant('{param:YOMORIDIR|}'));
  if CustomDir <> '' then
    Result := RemoveBackslashUnlessRoot(CustomDir)
  else
    Result := ExpandConstant('{localappdata}\Yomori');
end;

function ShouldShowYomoriTask: Boolean;
begin
  Result := not IsSmlUpdate and not WizardSilent and not DirExists(GetYomoriDestDir);
end;

function ShouldInstallYomori: Boolean;
begin
  if IsSmlUpdate then
    Result := False
  else if WizardSilent then
    Result := SilentYomoriRequested
  else
    Result := ShouldShowYomoriTask and WizardIsTaskSelected('yomori');
end;

function OnDownloadProgress(const Url, FileName: String; const Progress, ProgressMax: Int64): Boolean;
begin
  if ProgressMax <> 0 then
    Log(Format('Yomori download progress: %d / %d', [Progress, ProgressMax]));
  Result := True;
end;

procedure InitializeWizard;
begin
  DownloadPage := CreateDownloadPage(
    '正在下载 Yomori ' + YOMORI_VERSION + ' 绿色版',
    '正在从更快的官方镜像线路下载并核验 SHA-256，请稍候...',
    @OnDownloadProgress
  );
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

function ValidateMirrorSourceArg(var PrimaryUrl, SecondaryUrl: string; var NeedsProbe: Boolean): Boolean;
var
  SourceArg: string;
begin
  Result := True;
  NeedsProbe := False;
  SourceArg := Trim(ExpandConstant('{param:YOMORISOURCE|}'));
  if (SourceArg = '') or (LowerCase(SourceArg) = 'auto') then
  begin
    PrimaryUrl := YOMORI_GITEE_URL;
    SecondaryUrl := YOMORI_GITHUB_URL;
    NeedsProbe := True;
    Exit;
  end;

  if (LowerCase(SourceArg) = 'gitee') or (SourceArg = YOMORI_GITEE_URL) then
  begin
    PrimaryUrl := YOMORI_GITEE_URL;
    SecondaryUrl := YOMORI_GITHUB_URL;
    Exit;
  end;

  if (LowerCase(SourceArg) = 'github') or (SourceArg = YOMORI_GITHUB_URL) then
  begin
    PrimaryUrl := YOMORI_GITHUB_URL;
    SecondaryUrl := YOMORI_GITEE_URL;
    Exit;
  end;

  YomoriStageError := 'Yomori pin mismatch: ' + SourceArg;
  Result := False;
end;

procedure ProbeMirrorOrder(var PrimaryUrl, SecondaryUrl: string);
var
  HelperPath, OutPath: string;
  ExitCode: Integer;
  Lines: TArrayOfString;
begin
  HelperPath := ExpandConstant('{tmp}\yomori-helper.ps1');
  OutPath := ExpandConstant('{tmp}\yomori-mirrors.txt');
  ExtractTemporaryFile('yomori-helper.ps1');
  if RunHiddenPowerShell(HelperPath, '-Action Probe -OutFile "' + OutPath + '"', ExitCode) and (ExitCode = 0) then
  begin
    if LoadStringsFromFile(OutPath, Lines) and (GetArrayLength(Lines) >= 2) then
    begin
      if (Lines[0] = YOMORI_GITEE_URL) or (Lines[0] = YOMORI_GITHUB_URL) then
        PrimaryUrl := Lines[0];
      if (Lines[1] = YOMORI_GITEE_URL) or (Lines[1] = YOMORI_GITHUB_URL) then
        SecondaryUrl := Lines[1];
    end;
  end;
end;

function MirrorDisplayName(const Url: string): string;
begin
  if Url = YOMORI_GITEE_URL then
    Result := 'Gitee 国内镜像'
  else
    Result := 'GitHub 官方源';
end;

function TryDownloadMirror(const Url: string; var ErrMsg: string): Boolean;
begin
  Result := False;
  DownloadPage.Clear;
  DownloadPage.Add(Url, 'Yomori-2.6.5.zip', YOMORI_SHA256);
  DownloadPage.SetText('正在从 ' + MirrorDisplayName(Url) + ' 下载 Yomori ' + YOMORI_VERSION + '...', Url);
  try
    DownloadPage.Download;
    Result := True;
  except
    ErrMsg := GetExceptionMessage;
  end;
end;

function PrepareYomoriArchive: Boolean;
var
  PkgArg, PrimaryUrl, SecondaryUrl, Err1, Err2, DestDir: string;
  NeedsProbe: Boolean;
begin
  Result := True;
  VerifiedYomoriZip := '';
  YomoriStageError := '';

  if not ShouldInstallYomori then
    Exit;

  DestDir := GetYomoriDestDir;
  if DirExists(DestDir) then
  begin
    Log('Existing Yomori directory left unchanged: ' + DestDir);
    Exit;
  end;

  if not ValidateMirrorSourceArg(PrimaryUrl, SecondaryUrl, NeedsProbe) then
  begin
    Result := False;
    Exit;
  end;

  PkgArg := Trim(ExpandConstant('{param:YOMORIPACKAGE|}'));
  if PkgArg <> '' then
  begin
    if not FileExists(PkgArg) then
    begin
      YomoriStageError := 'Yomori package not found: ' + PkgArg;
      Result := False;
      Exit;
    end;
    if LowerCase(GetSHA256OfFile(PkgArg)) <> YOMORI_SHA256 then
    begin
      YomoriStageError := 'Yomori SHA-256 mismatch';
      Result := False;
      Exit;
    end;
    VerifiedYomoriZip := PkgArg;
    Exit;
  end;

  DownloadPage.Show;
  try
    if NeedsProbe then
    begin
      DownloadPage.SetText('正在自动测速选择 Gitee / GitHub 更快线路...', '');
      ProbeMirrorOrder(PrimaryUrl, SecondaryUrl);
    end;
    if TryDownloadMirror(PrimaryUrl, Err1) then
    begin
      VerifiedYomoriZip := ExpandConstant('{tmp}\Yomori-2.6.5.zip');
      Exit;
    end;
    Log('Primary mirror failed (' + PrimaryUrl + '): ' + Err1);
    if TryDownloadMirror(SecondaryUrl, Err2) then
    begin
      VerifiedYomoriZip := ExpandConstant('{tmp}\Yomori-2.6.5.zip');
      Exit;
    end;
    Log('Secondary mirror failed (' + SecondaryUrl + '): ' + Err2);
    YomoriStageError := 'Yomori download failed: ' + Err1 + '; ' + Err2;
    if not WizardSilent then
    begin
      if SuppressibleMsgBox(
        '下载 Yomori ' + YOMORI_VERSION + ' 失败（已自动尝试 Gitee 与 GitHub 线路）：'#13#10 +
        Err1 + #13#10 + Err2 + #13#10#13#10 +
        '是否跳过 Yomori，继续安装护肝酱？',
        mbConfirmation, MB_YESNO, IDNO
      ) = IDYES then
      begin
        YomoriStageError := '';
        Result := True;
        Exit;
      end;
    end;
    Result := False;
  finally
    DownloadPage.Hide;
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpReady) and not WizardSilent then
  begin
    if not PrepareYomoriArchive then
    begin
      if YomoriStageError <> '' then
        MsgBox(YomoriStageError, mbError, MB_OK);
      Result := False;
    end;
  end;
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
  if WizardSilent then
  begin
    if not PrepareYomoriArchive then
    begin
      if YomoriStageError <> '' then
        Result := YomoriStageError
      else
        Result := 'Yomori preparation failed';
      Exit;
    end;
  end;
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
  HelperPath, DestDir: string;
  ExitCode: Integer;
begin
  if CurStep = ssPostInstall then
  begin
    CleanupLegacyCustomInstallerArtifacts;

    if VerifiedYomoriZip <> '' then
    begin
      HelperPath := ExpandConstant('{tmp}\yomori-helper.ps1');
      DestDir := GetYomoriDestDir;
      ExtractTemporaryFile('yomori-helper.ps1');
      if (not RunHiddenPowerShell(HelperPath, '-Action Extract -ZipPath "' + VerifiedYomoriZip + '" -DestDir "' + DestDir + '"', ExitCode)) or (ExitCode <> 0) then
      begin
        if not WizardSilent then
          MsgBox('解压 Yomori ' + YOMORI_VERSION + ' 失败，请检查目标目录权限或磁盘空间。', mbError, MB_OK);
        RaiseException('Yomori extraction failed');
      end;
    end;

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
