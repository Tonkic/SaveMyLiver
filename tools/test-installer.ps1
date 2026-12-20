[CmdletBinding()]
param([string]$InstallerZip='', [string]$YomoriPackage='')
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if (!$InstallerZip) { $InstallerZip=Join-Path $PSScriptRoot '..\dist\SaveMyLiver-windows-x64-installer.zip' }
$InstallerZip=(Resolve-Path -LiteralPath $InstallerZip).Path
$setup=Join-Path (Split-Path $InstallerZip) 'SaveMyLiver-Setup.exe'
if (!('SmlTestShortcut' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

public static class SmlTestShortcut {
    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    private class ShellLink {}

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("000214F9-0000-0000-C000-000000000046")]
    private interface IShellLinkW {
        void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszFile, int cch, IntPtr pfd, uint fFlags);
        void GetIDList(out IntPtr ppidl);
        void SetIDList(IntPtr pidl);
        void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszName, int cch);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string pszName);
        void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszDir, int cch);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string pszDir);
        void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszArgs, int cch);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string pszArgs);
        void GetHotkey(out short pwHotkey);
        void SetHotkey(short wHotkey);
        void GetShowCmd(out int piShowCmd);
        void SetShowCmd(int iShowCmd);
        void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszIconPath, int cch, out int piIcon);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string pszIconPath, int iIcon);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string pszPathRel, uint dwReserved);
        void Resolve(IntPtr hwnd, uint fFlags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string pszFile);
    }

    public static string[] Read(string lnkPath) {
        var link = (IShellLinkW)new ShellLink();
        ((IPersistFile)link).Load(lnkPath, 0);
        var path = new StringBuilder(1024);
        var work = new StringBuilder(1024);
        var args = new StringBuilder(2048);
        link.GetPath(path, path.Capacity, IntPtr.Zero, 0);
        link.GetWorkingDirectory(work, work.Capacity);
        link.GetArguments(args, args.Capacity);
        return new[] { path.ToString(), work.ToString(), args.ToString() };
    }
}
'@
}
function Assert([bool]$Condition,[string]$Message) { if (!$Condition) { throw $Message } }
function Expect-Failure([string]$Program,[string[]]$Arguments,[string]$Pattern) {
    $ErrorActionPreference='Continue'
    $PSNativeCommandUseErrorActionPreference=$false
    $log= & $Program @Arguments 2>&1 | Out-String
    $code=$LASTEXITCODE
    if ($code -eq 0 -or $log -notmatch $Pattern) { throw "Unexpected result: $log" }
}
$base=if ($env:PI_SCRATCH_DIR) { $env:PI_SCRATCH_DIR } else { [IO.Path]::GetTempPath() }
$root=Join-Path $base ('sml-test-'+[guid]::NewGuid().ToString('N'))
$profileRoot=Join-Path $root 'profile'
$localRoot=Join-Path $root 'local'
$appRoot=Join-Path $root 'roaming'
$install=Join-Path $root '中文 路径'
$vars=@{USERPROFILE=$profileRoot;LOCALAPPDATA=$localRoot;APPDATA=$appRoot;TEMP=$root;TMP=$root;SML_HOME=(Join-Path $root 'sml')}
$saved=@{}
New-Item -ItemType Directory -Path $root | Out-Null
try {
    foreach ($key in $vars.Keys) {
        $saved[$key]=[Environment]::GetEnvironmentVariable($key)
        [Environment]::SetEnvironmentVariable($key,$vars[$key])
    }
    Assert ($env:USERPROFILE -eq $profileRoot -and $env:LOCALAPPDATA -eq $localRoot -and $env:APPDATA -eq $appRoot) 'isolation failed'
    $config=Join-Path $profileRoot '.pi\agent\mcp.json'
    New-Item -ItemType Directory -Path (Split-Path $config),$localRoot,$appRoot | Out-Null
    [IO.File]::WriteAllText($config,'{"mcpServers":{"other":{"command":"keep"},"savemyliver":{"custom":42}}}')
    Expand-Archive -LiteralPath $InstallerZip -DestinationPath $root
    $launcher=Join-Path $root 'SaveMyLiver-windows-x64-installer\SaveMyLiver-Setup.exe'
    $exe=Join-Path $install 'savemyliver.exe'
    $yomori=Join-Path $localRoot 'Yomori'
    $menu=Join-Path $appRoot 'Microsoft\Windows\Start Menu\Programs\SaveMyLiver'
    $link=Join-Path $menu 'Uninstall SaveMyLiver.lnk'
    $params=@('-NonInteractive','-InstallDir',$install)
    & $setup @params
    Assert ($LASTEXITCODE -eq 0 -and [IO.File]::Exists($exe) -and !(Test-Path $yomori)) 'standalone setup failed'
    $pi=[IO.File]::ReadAllText($config)
    $servers=($pi|ConvertFrom-Json).mcpServers
    Assert ($servers.other.command -eq 'keep' -and $servers.savemyliver.custom -eq 42 -and $servers.savemyliver.command -eq $exe) 'PI merge failed'
    $shortcut=[SmlTestShortcut]::Read($link)
    Assert ($shortcut[1] -eq $install -and $shortcut[2].Contains($install)) 'wrong uninstall link'
    $reply='{"jsonrpc":"2.0","id":1,"method":"tools/list"}' | & $exe mcp | ConvertFrom-Json
    Assert ('event_record' -in $reply.result.tools.name -and 'game_analyze' -in $reply.result.tools.name) 'MCP discovery failed'
    $sample=Join-Path $install 'event_packs\reuse\graph.json'
    $readme=Join-Path $install 'README.md'
    $manifest=Join-Path $install 'installer-manifest.json'
    [IO.File]::WriteAllText($sample,'preserve')
    [IO.File]::WriteAllText($readme,'old')
    [IO.File]::WriteAllText($config,'{')
    Expect-Failure $setup $params 'MCP registration failed'
    Assert ([IO.File]::ReadAllText($readme) -eq 'old' -and [IO.File]::ReadAllText($config) -eq '{') 'rollback failed'
    [IO.File]::WriteAllText($config,$pi)
    & $launcher @params
    Assert ($LASTEXITCODE -eq 0 -and [IO.File]::ReadAllText($readme) -ne 'old' -and [IO.File]::ReadAllText($config) -ceq $pi) 'upgrade failed'
    Expect-Failure $setup ($params+@('-InstallYomori','-YomoriPackage',$InstallerZip)) 'Yomori SHA-256 mismatch'
    Assert (!(Test-Path $yomori)) 'bad ZIP accepted'
    if ($YomoriPackage) {
        & $setup @params -InstallYomori -YomoriPackage $YomoriPackage
        Assert ($LASTEXITCODE -eq 0 -and [IO.File]::Exists((Join-Path $yomori 'Yomori.exe'))) 'verified upstream import failed'
    } else { [void][IO.Directory]::CreateDirectory($yomori) }
    $marker=Join-Path $yomori 'config.json'
    [IO.File]::WriteAllText($marker,'keep')
    & $setup @params -InstallYomori
    Assert ($LASTEXITCODE -eq 0 -and [IO.File]::ReadAllText($marker) -eq 'keep') 'existing Yomori modified'
    $original=[IO.File]::ReadAllText($manifest)
    $bad=$original|ConvertFrom-Json
    $bad.managedFiles+=@('../outside.txt')
    $outside=Join-Path $root 'outside.txt'
    [IO.File]::WriteAllText($outside,'keep')
    [IO.File]::WriteAllText($manifest,($bad|ConvertTo-Json -Depth 8))
    $remove=Join-Path $install 'uninstall.ps1'
    $savedPsModule = $env:PSModulePath
    $env:PSModulePath = $null
    try {
        Expect-Failure 'powershell.exe' @('-NoProfile','-ExecutionPolicy','Bypass','-File',$remove,'-Mode','Uninstall','-NonInteractive') 'Unknown managed file'
        Assert ([IO.File]::Exists($outside) -and [IO.File]::Exists($exe)) 'bad manifest accepted'
        [IO.File]::WriteAllText($manifest,$original)
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $remove -Mode Uninstall -NonInteractive
        Assert ($LASTEXITCODE -eq 0 -and ![IO.File]::Exists($exe) -and ![IO.File]::Exists($link)) 'custom uninstall failed'
    } finally {
        $env:PSModulePath = $savedPsModule
    }
    Assert ([IO.File]::ReadAllText($sample) -eq 'preserve' -and [IO.File]::ReadAllText($config) -ceq $pi -and [IO.File]::Exists($marker)) 'user data lost'
    Write-Output 'installer isolated acceptance OK'
} finally {
    foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key,$saved[$key]) }
    if ((Split-Path $root -Leaf) -match '^sml-test-[a-f0-9]{32}$' -and (Split-Path $root) -eq $base.TrimEnd('\')) { [IO.Directory]::Delete($root,$true) }
}
