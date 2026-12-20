[CmdletBinding()]
param(
    [ValidateSet('Install','Uninstall')][string]$Mode='Install',
    [string]$InstallDir,
    [switch]$NonInteractive, [switch]$InstallYomori,
    [string]$YomoriPackage, [string]$YomoriVersion, [string]$YomoriSource, [string]$YomoriSha256
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if (!$InstallDir) {
    $InstallDir=if ($Mode -eq 'Uninstall' -and $PSCommandPath.EndsWith('uninstall.ps1')) { $PSScriptRoot } else { Join-Path $env:LOCALAPPDATA 'SaveMyLiver' }
}
$InstallDir=[IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
if ($InstallDir -notmatch '^[a-z]:\\.+' -or $InstallDir -in @($env:USERPROFILE,$env:APPDATA,$env:LOCALAPPDATA,$env:SystemRoot)) { throw 'Choose a dedicated local application directory' }
$menu=Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SaveMyLiver'
$exe=Join-Path $InstallDir 'savemyliver.exe'
$manifestPath=Join-Path $InstallDir 'installer-manifest.json'
$allowed=@('savemyliver.exe','Install-PI.cmd','INSTALL.md','LICENSE','README.md','THIRD-PARTY-ICONS.txt','.agents/servers/savemyliver.json','.pi/mcp.json','community/index.json','community/reuse.smlpack','community/tv-entry.smlpack','community/walkthrough.smlpack','docs/agent-quickstart.md','docs/design.md','docs/evidence-memory.md','docs/plugins.md','examples/replay.json','examples/reuse.json','ideas/index.html')
$defaults=@('event_packs/reuse/graph.json','event_packs/tv-entry/graph.json','event_packs/walkthrough/graph.json')
$entries=@('uninstall.ps1','Uninstall-SaveMyLiver.cmd','installer-manifest.json')
$links=@('SaveMyLiver.lnk','Uninstall SaveMyLiver.lnk')
function Get-Sha256Hex([string]$Path) {
    $sha=[Security.Cryptography.SHA256]::Create()
    $stream=[IO.File]::OpenRead($Path)
    try { return ([BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','').ToLowerInvariant()) }
    finally { $stream.Dispose(); $sha.Dispose() }
}
function Extract-Zip([string]$Archive,[string]$Destination) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [void][IO.Directory]::CreateDirectory($Destination)
    [IO.Compression.ZipFile]::ExtractToDirectory($Archive,$Destination)
}
if (!('SmlShortcut' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

public static class SmlShortcut {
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

    public static void Save(string lnkPath, string target, string args, string workDir) {
        var link = (IShellLinkW)new ShellLink();
        link.SetPath(target);
        link.SetArguments(args);
        link.SetWorkingDirectory(workDir);
        ((IPersistFile)link).Save(lnkPath, false);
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
function Check-Path([string]$Path) {
    for ($p=$Path; $p; $p=[IO.Path]::GetDirectoryName($p)) {
        if ([IO.File]::Exists($p) -or [IO.Directory]::Exists($p)) {
            if ([IO.File]::GetAttributes($p) -band [IO.FileAttributes]::ReparsePoint) { throw "Linked path refused: $p" }
        }
    }
}
function Read-Manifest([string]$Path) {
    $m=Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($m.product -cne 'SaveMyLiver' -or $m.format -ne 1 -or $m.portable -cne 'SaveMyLiver-windows-x64-portable.zip' -or $m.managedFiles -cnotcontains 'savemyliver.exe') { throw 'Invalid installation manifest' }
    foreach ($name in $m.managedFiles) { if ($name -isnot [string] -or $name -cnotin $allowed) { throw 'Unknown managed file' } }
    foreach ($name in $m.defaultFiles) { if ($name -isnot [string] -or $name -cnotin $defaults) { throw 'Unknown sample file' } }
    return $m
}
foreach ($name in ($allowed+$defaults+$entries)) { Check-Path (Join-Path $InstallDir $name) }
foreach ($name in $links) { Check-Path (Join-Path $menu $name) }
$old=@()
if (Test-Path -LiteralPath $manifestPath -PathType Leaf) { $old=@((Read-Manifest $manifestPath).managedFiles) }
if ($Mode -eq 'Uninstall') {
    if (!$old.Count) { Write-Host 'Not installed.'; exit 0 }
    if (!$NonInteractive -and (Read-Host "卸载 $InstallDir 的程序文件并保留用户资料和 PI 配置？(y/N)") -notin @('y','yes','是')) { exit 0 }
    foreach ($name in ($old+$entries)) {
        if ($name -eq '.pi/mcp.json') { continue }
        [IO.File]::Delete((Join-Path $InstallDir $name))
    }
    foreach ($name in $links) {
        $path=Join-Path $menu $name
        if ([IO.File]::Exists($path) -and ([SmlShortcut]::Read($path)[1] -eq $InstallDir)) { [IO.File]::Delete($path) }
    }
    Write-Host 'Program removed. User data and PI settings preserved.'
    exit 0
}
$package=Split-Path -Parent $PSScriptRoot
$sourceManifest=Join-Path $package 'installer-manifest.json'
$manifest=Read-Manifest $sourceManifest
$portable=Join-Path $package $manifest.portable
if ((Get-Sha256Hex $portable) -ne $manifest.portableSha256) { throw 'Portable checksum mismatch' }
$wantYomori=[bool]$InstallYomori
if (!$NonInteractive -and !$wantYomori) { $wantYomori=(Read-Host '同时从 GitHub 下载并安装 Yomori 2.6.5 绿色版？(Y/n)') -in @('','y','yes','是') }
$work=Join-Path ([IO.Path]::GetTempPath()) ('sml-install-'+[guid]::NewGuid().ToString('N'))
$journal=[Collections.Stack]::new()
function Put-File([string]$From,[string]$To) {
    Check-Path $To
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($To))
    $prior=$null
    if ([IO.File]::Exists($To)) {
        $prior=Join-Path $work ('backup-'+$journal.Count)
        [IO.File]::Copy($To,$prior)
    }
    $stage=$To+'.'+[guid]::NewGuid().ToString('N')
    try {
        [IO.File]::Copy($From,$stage)
        if ($prior) { [IO.File]::Replace($stage,$To,($stage+'.old')) }
        else { [IO.File]::Move($stage,$To) }
        $journal.Push(@{path=$To; prior=$prior})
        if ($prior) { [IO.File]::Delete($stage+'.old') }
    } finally { [IO.File]::Delete($stage) }
}
function Add-Yomori {
    $pin=$manifest.yomori
    $url='https://github.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip'
    $hash='9ddff66f2d38a7d544a40f6b5955eef31fcb406a41265ec235aa8e5842875d4d'
    if ($pin.available -ne $true -or $pin.version -ne '2.6.5' -or $pin.source -cne $url -or $pin.sha256 -ne $hash -or ($YomoriVersion -and $YomoriVersion -ne $pin.version) -or ($YomoriSource -and $YomoriSource -cne $url) -or ($YomoriSha256 -and $YomoriSha256 -ne $hash)) { throw 'Yomori pin mismatch' }
    $dest=Join-Path $env:LOCALAPPDATA 'Yomori'
    Check-Path $dest
    if (Test-Path -LiteralPath $dest) { Write-Host 'Existing Yomori directory left unchanged.'; return }
    $zip=Join-Path $work 'Yomori.zip'
    if ($YomoriPackage) { [IO.File]::Copy($YomoriPackage,$zip) }
    else {
        $ProgressPreference='SilentlyContinue'
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zip -TimeoutSec 180
    }
    if ((Get-Sha256Hex $zip) -ne $hash) { throw 'Yomori SHA-256 mismatch' }
    $unpack=Join-Path $work 'upstream'
    Extract-Zip $zip $unpack
    $folder=Join-Path $unpack 'Yomori-winui3-2.6.5-x64'
    foreach ($name in @('Yomori.exe','agent-rust/Yomori.Agent.exe','LICENSE.txt')) { if (![IO.File]::Exists((Join-Path $folder $name))) { throw 'Incomplete Yomori ZIP' } }
    [IO.Directory]::Move($folder,$dest)
    $journal.Push(@{path=$dest;prior=$folder;directory=$true})
    Write-Host "Yomori: $dest\Yomori.exe"
}
$keep=$true
try {
    New-Item -ItemType Directory -Path $work | Out-Null
    $keep=$false
    $payload=Join-Path $work 'payload'
    Extract-Zip $portable $payload
    $root=Join-Path $payload 'SaveMyLiver'
    if ($wantYomori) { Add-Yomori }
    foreach ($name in (@($manifest.managedFiles)+@($manifest.defaultFiles))) {
        $path=Join-Path $InstallDir $name
        if ([IO.File]::Exists($path)) {
            if ($name -in $defaults -or $name -eq '.pi/mcp.json') { continue }
            if ($name -notin $old) { throw "Unmanaged file: $path" }
        }
        Put-File (Join-Path $root $name) $path
    }
    Put-File $PSCommandPath (Join-Path $InstallDir 'uninstall.ps1')
    Put-File (Join-Path $package 'Uninstall-SaveMyLiver.cmd') (Join-Path $InstallDir 'Uninstall-SaveMyLiver.cmd')
    Put-File $sourceManifest $manifestPath
    foreach ($name in $links) {
        $path=Join-Path $work $name
        if ($name -eq $links[0]) {
            [SmlShortcut]::Save($path, $exe, 'gui', $InstallDir)
        } else {
            $psExe=Join-Path $PSHOME 'powershell.exe'
            $psArgs='-NoProfile -ExecutionPolicy Bypass -File "'+(Join-Path $InstallDir 'uninstall.ps1')+'" -Mode Uninstall'
            [SmlShortcut]::Save($path, $psExe, $psArgs, $InstallDir)
        }
        Put-File $path (Join-Path $menu $name)
    }
    # Optional auto-merge for any detected MCP host configs.
    & $exe install | Out-Null
    if ($LASTEXITCODE) { throw 'MCP registration failed' }
} catch {
    $failure=$_
    while ($journal.Count) {
        $entry=$journal.Pop()
        try {
            if ($entry.ContainsKey('directory')) { [IO.Directory]::Move($entry.path,$entry.prior) }
            elseif ($entry.prior) { [IO.File]::Copy($entry.prior,$entry.path,$true) }
            else { [IO.File]::Delete($entry.path) }
        } catch { $keep=$true; Write-Warning "Rollback incomplete: $($entry.path); backups: $work" }
    }
    throw $failure
} finally {
    if (!$keep -and [IO.Directory]::Exists($work) -and (Split-Path $work -Leaf) -match '^sml-install-[0-9a-f]{32}$') { [IO.Directory]::Delete($work,$true) }
}
Write-Host "Installed to $InstallDir. Any MCP host can run '$exe mcp' (run 'savemyliver.exe mcp-config all' for config snippets)."
