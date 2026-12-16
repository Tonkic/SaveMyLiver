; Local wrapper only. Install, upgrade and verify through the same per-user ZIP installer.
[Setup]
AppName=SaveMyLiver
AppVersion={#ProductVersion}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
CreateAppDir=no
Uninstallable=no
OutputDir={#Destination}
OutputBaseFilename=SaveMyLiver-Setup
Compression=none
WizardStyle=modern

[Files]
Source: "{#Bundle}"; DestDir: "{tmp}"; DestName: "runtime.zip"; Flags: deleteafterinstall
Source: "..\Install-SaveMyLiver.ps1"; DestDir: "{tmp}"; Flags: deleteafterinstall

[Code]
procedure CurStepChanged(Step: TSetupStep);
var
  ResultCode: Integer;
  Args: String;
begin
  if Step <> ssPostInstall then Exit;
  Args := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + ExpandConstant('{tmp}\Install-SaveMyLiver.ps1') +
          '" -ZipPath "' + ExpandConstant('{tmp}\runtime.zip') + '" -Sha256 {#Digest}';
  if not WizardSilent then Args := Args + ' -LaunchHud';
  if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'), Args, '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
    RaiseException('Unable to start the SaveMyLiver installer.');
  if ResultCode <> 0 then RaiseException('SaveMyLiver installation failed. Check the ZIP and running applications.');
end;
