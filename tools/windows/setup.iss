; Local wrapper only. Install, upgrade and verify through the same per-user ZIP installer.
[Setup]
AppName=SaveMyLiver
AppVersion={#ProductVersion}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CreateAppDir=no
Uninstallable=no
OutputDir={#Destination}
OutputBaseFilename=SaveMyLiver-Setup
Compression=none
WizardStyle=modern

[Files]
Source: "{#Bundle}"; DestName: "runtime.zip"; Flags: dontcopy
Source: "..\Install-SaveMyLiver.ps1"; Flags: dontcopy

[Code]
function SetProcessVariable(Name, Value: String): Boolean;
  external 'SetEnvironmentVariableW@kernel32.dll stdcall';

// Errors in ssPostInstall can still return zero in silent mode. Fail during
// preparation, before the wizard can report a successful installation.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
  Args, PreviousModules: String;
begin
  Result := 'Unable to extract the verified installer and runtime.';
  try
    ExtractTemporaryFile('runtime.zip');
    ExtractTemporaryFile('Install-SaveMyLiver.ps1');
  except
    Exit;
  end;
  Args := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + ExpandConstant('{tmp}\Install-SaveMyLiver.ps1') +
          '" -ZipPath "' + ExpandConstant('{tmp}\runtime.zip') + '" -Sha256 {#Digest}';
  if not WizardSilent then Args := Args + ' -LaunchHud';
  // A parent pwsh can export modules incompatible with Windows PowerShell.
  // Only use system modules for this process, never write user overrides.
  PreviousModules := GetEnv('PSModulePath');
  Result := 'Unable to start Windows PowerShell with system modules.';
  if not SetProcessVariable('PSModulePath', ExpandConstant('{sys}\WindowsPowerShell\v1.0\Modules')) then Exit;
  try
    if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'), Args,
                ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, ResultCode) then Exit;
    if ResultCode <> 0 then begin
      Result := 'SaveMyLiver installation failed (exit ' + IntToStr(ResultCode) + '). Check the ZIP and running applications.';
      Exit;
    end;
    Result := '';
  finally
    SetProcessVariable('PSModulePath', PreviousModules);
  end;
end;
