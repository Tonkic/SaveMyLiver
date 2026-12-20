[CmdletBinding()]
param(
    [ValidateSet('Install','Uninstall')][string]$Mode='Install',
    [string]$InstallDir,
    [switch]$NonInteractive, [switch]$InstallYomori,
    [switch]$NoDesktopShortcut, [switch]$NoStartMenuShortcut,
    [string]$YomoriPackage, [string]$YomoriVersion, [string]$YomoriSource, [string]$YomoriSha256
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if (!$InstallDir) {
    $InstallDir=if ($Mode -eq 'Uninstall' -and $PSCommandPath.EndsWith('uninstall.ps1')) { $PSScriptRoot } else { Join-Path $env:LOCALAPPDATA 'SaveMyLiver' }
}
$InstallDir=[IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
if ($InstallDir -notmatch '^[a-zA-Z]:\\.+' -or $InstallDir -in @($env:USERPROFILE,$env:APPDATA,$env:LOCALAPPDATA,$env:SystemRoot)) { throw 'Choose a dedicated local application directory' }
$realProfile=[IO.Path]::GetFullPath([Environment]::GetFolderPath('UserProfile')).TrimEnd('\')
$envProfile=[IO.Path]::GetFullPath($env:USERPROFILE).TrimEnd('\')
$isIsolated=$envProfile -ine $realProfile
$desktopDir=if ($isIsolated) { Join-Path $env:USERPROFILE 'Desktop' } else { [Environment]::GetFolderPath('Desktop') }
$desktopLinkName='护肝酱.lnk'
$desktopLinkPath=if ($desktopDir) { Join-Path $desktopDir $desktopLinkName } else { $null }
$menu=Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SaveMyLiver'
$exe=Join-Path $InstallDir 'savemyliver.exe'
$manifestPath=Join-Path $InstallDir 'installer-manifest.json'
$allowed=@('savemyliver.exe','Install-PI.cmd','INSTALL.md','LICENSE','README.md','THIRD-PARTY-ICONS.txt','.agents/servers/savemyliver.json','.pi/mcp.json','community/index.json','community/reuse.smlpack','community/tv-entry.smlpack','community/walkthrough.smlpack','docs/agent-quickstart.md','docs/design.md','docs/evidence-memory.md','docs/plugins.md','examples/replay.json','examples/reuse.json','ideas/index.html')
$defaults=@('event_packs/reuse/graph.json','event_packs/tv-entry/graph.json','event_packs/walkthrough/graph.json')
$entries=@('uninstall.ps1','Uninstall-SaveMyLiver.cmd','installer-manifest.json')
$links=@('护肝酱 SaveMyLiver.lnk','护肝酱 桌宠.lnk','卸载 护肝酱 SaveMyLiver.lnk')
$legacyLinks=@('SaveMyLiver.lnk','Uninstall SaveMyLiver.lnk')
$legacyCmds=@('SaveMyLiver.cmd','Uninstall SaveMyLiver.cmd')
$yomoriGitee='https://gitee.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip'
$yomoriGithub='https://github.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip'
$yomoriAllowed=@($yomoriGitee,$yomoriGithub)
$yomoriHash='9ddff66f2d38a7d544a40f6b5955eef31fcb406a41265ec235aa8e5842875d4d'
$uninstallRegKey='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SaveMyLiver'
$appPathsRegKey='HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\savemyliver.exe'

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
if (!('SmlSetupNative' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Net;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;
using System.Threading.Tasks;

public static class SmlSetupNative {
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

    [DllImport("shell32.dll")]
    private static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);

    public static void SaveShortcut(string lnkPath, string target, string args, string workDir, string description, string iconPath, int iconIndex) {
        var link = (IShellLinkW)new ShellLink();
        link.SetPath(target);
        if (!string.IsNullOrEmpty(args)) link.SetArguments(args);
        link.SetWorkingDirectory(workDir);
        if (!string.IsNullOrEmpty(description)) link.SetDescription(description);
        if (!string.IsNullOrEmpty(iconPath)) link.SetIconLocation(iconPath, iconIndex);
        ((IPersistFile)link).Save(lnkPath, false);
    }

    public static string[] ReadShortcut(string lnkPath) {
        var link = (IShellLinkW)new ShellLink();
        ((IPersistFile)link).Load(lnkPath, 0);
        var path = new StringBuilder(1024);
        var work = new StringBuilder(1024);
        var args = new StringBuilder(2048);
        var desc = new StringBuilder(1024);
        var icon = new StringBuilder(1024);
        int iconIndex = 0;
        link.GetPath(path, path.Capacity, IntPtr.Zero, 0);
        link.GetWorkingDirectory(work, work.Capacity);
        link.GetArguments(args, args.Capacity);
        link.GetDescription(desc, desc.Capacity);
        link.GetIconLocation(icon, icon.Capacity, out iconIndex);
        return new[] { path.ToString(), work.ToString(), args.ToString(), desc.ToString(), icon.ToString() };
    }

    public static void NotifyShell() {
        SHChangeNotify(0x08000000, 0x0000, IntPtr.Zero, IntPtr.Zero);
    }

    public static long ProbeZipUrl(string url, int timeoutMs) {
        try {
            ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
        } catch {}
        var sw = Stopwatch.StartNew();
        try {
            var req = (HttpWebRequest)WebRequest.Create(url);
            req.Method = "GET";
            req.AddRange(0, 65535);
            req.Timeout = timeoutMs;
            req.ReadWriteTimeout = timeoutMs;
            req.UserAgent = "SaveMyLiver-Setup/0.1";
            using (var resp = (HttpWebResponse)req.GetResponse()) {
                int code = (int)resp.StatusCode;
                if (code != 200 && code != 206) return -1;
                using (var stream = resp.GetResponseStream()) {
                    if (stream == null) return -1;
                    var buf = new byte[65536];
                    int read = 0;
                    while (read < buf.Length) {
                        int n = stream.Read(buf, read, buf.Length - read);
                        if (n <= 0) break;
                        read += n;
                    }
                    if (read < 4 || buf[0] != 0x50 || buf[1] != 0x4B || buf[2] != 0x03 || buf[3] != 0x04) {
                        return -1;
                    }
                }
            }
            sw.Stop();
            return sw.ElapsedMilliseconds;
        } catch {
            return -1;
        }
    }

    public static string[] RankZipUrls(string[] urls, int timeoutMs) {
        var tasks = new Task<long>[urls.Length];
        for (int i = 0; i < urls.Length; i++) {
            string u = urls[i];
            tasks[i] = Task.Run(() => ProbeZipUrl(u, timeoutMs));
        }
        Task.WaitAll(tasks);
        var entries = new List<Tuple<long, int, string>>();
        for (int i = 0; i < urls.Length; i++) {
            long ms = tasks[i].Result;
            entries.Add(Tuple.Create(ms >= 0 ? ms : long.MaxValue, i, urls[i]));
        }
        entries.Sort((a, b) => {
            int cmp = a.Item1.CompareTo(b.Item1);
            return cmp != 0 ? cmp : a.Item2.CompareTo(b.Item2);
        });
        var output = new string[entries.Count];
        for (int i = 0; i < entries.Count; i++) {
            output[i] = entries[i].Item3 + "|" + (entries[i].Item1 == long.MaxValue ? "-1" : entries[i].Item1.ToString());
        }
        return output;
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
function Check-LeafNotReparse([string]$Path) {
    if ($Path -and ([IO.File]::Exists($Path) -or [IO.Directory]::Exists($Path))) {
        if ([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint) { throw "Linked path refused: $Path" }
    }
}
function Read-Manifest([string]$Path) {
    $m=Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($m.product -cne 'SaveMyLiver' -or $m.format -ne 1 -or $m.portable -cne 'SaveMyLiver-windows-x64-portable.zip' -or $m.managedFiles -cnotcontains 'savemyliver.exe') { throw 'Invalid installation manifest' }
    foreach ($name in $m.managedFiles) { if ($name -isnot [string] -or $name -cnotin $allowed) { throw 'Unknown managed file' } }
    foreach ($name in $m.defaultFiles) { if ($name -isnot [string] -or $name -cnotin $defaults) { throw 'Unknown sample file' } }
    return $m
}
function Same-Dir([string]$A,[string]$B) {
    if (!$A -or !$B) { return $false }
    try { return ([IO.Path]::GetFullPath($A).TrimEnd('\') -ieq [IO.Path]::GetFullPath($B).TrimEnd('\')) }
    catch { return $false }
}
function Remove-WindowsRegistration {
    if ($isIsolated) { return }
    try {
        if (Test-Path -LiteralPath $uninstallRegKey) {
            $loc=(Get-ItemProperty -LiteralPath $uninstallRegKey -ErrorAction SilentlyContinue).InstallLocation
            if (Same-Dir $loc $InstallDir) { Remove-Item -LiteralPath $uninstallRegKey -Force -ErrorAction SilentlyContinue }
        }
        if (Test-Path -LiteralPath $appPathsRegKey) {
            $ap=(Get-ItemProperty -LiteralPath $appPathsRegKey -ErrorAction SilentlyContinue).Path
            if (Same-Dir $ap $InstallDir) { Remove-Item -LiteralPath $appPathsRegKey -Force -ErrorAction SilentlyContinue }
        }
    } catch {}
}
function Write-WindowsRegistration([string]$Version) {
    if ($isIsolated) { return }
    try {
        New-Item -Path $uninstallRegKey -Force | Out-Null
        Set-ItemProperty -LiteralPath $uninstallRegKey -Name 'DisplayName' -Value '护肝酱 (SaveMyLiver)'
        Set-ItemProperty -LiteralPath $uninstallRegKey -Name 'DisplayVersion' -Value $Version
        Set-ItemProperty -LiteralPath $uninstallRegKey -Name 'Publisher' -Value 'SaveMyLiver'
        Set-ItemProperty -LiteralPath $uninstallRegKey -Name 'InstallLocation' -Value $InstallDir
        Set-ItemProperty -LiteralPath $uninstallRegKey -Name 'DisplayIcon' -Value "`"$exe`",0"
        Set-ItemProperty -LiteralPath $uninstallRegKey -Name 'UninstallString' -Value "`"$InstallDir\Uninstall-SaveMyLiver.cmd`""
        New-ItemProperty -LiteralPath $uninstallRegKey -Name 'NoModify' -PropertyType DWord -Value 1 -Force | Out-Null
        New-ItemProperty -LiteralPath $uninstallRegKey -Name 'NoRepair' -PropertyType DWord -Value 1 -Force | Out-Null

        New-Item -Path $appPathsRegKey -Force | Out-Null
        Set-ItemProperty -LiteralPath $appPathsRegKey -Name '(Default)' -Value $exe
        Set-ItemProperty -LiteralPath $appPathsRegKey -Name 'Path' -Value $InstallDir
    } catch {
        Write-Warning "Registry registration skipped: $_"
    }
}

foreach ($name in ($allowed+$defaults+$entries)) { Check-Path (Join-Path $InstallDir $name) }
foreach ($name in ($links+$legacyLinks+$legacyCmds)) { Check-Path (Join-Path $menu $name) }
Check-LeafNotReparse $desktopLinkPath
$old=@()
if (Test-Path -LiteralPath $manifestPath -PathType Leaf) { $old=@((Read-Manifest $manifestPath).managedFiles) }
if ($Mode -eq 'Uninstall') {
    if (!$old.Count) { Write-Host 'Not installed.'; exit 0 }
    if (!$NonInteractive -and (Read-Host "卸载 $InstallDir 的程序文件并保留活动包、用户资料和宿主配置？(y/N)") -notin @('y','yes','是')) { exit 0 }
    foreach ($name in ($old+$entries)) {
        if ($name -eq '.pi/mcp.json') { continue }
        $target=Join-Path $InstallDir $name
        if ([IO.File]::Exists($target)) { [IO.File]::Delete($target) }
    }
    foreach ($name in ($links+$legacyLinks)) {
        $path=Join-Path $menu $name
        if ([IO.File]::Exists($path) -and (Same-Dir ([SmlSetupNative]::ReadShortcut($path)[1]) $InstallDir)) { [IO.File]::Delete($path) }
    }
    foreach ($name in $legacyCmds) {
        $path=Join-Path $menu $name
        if ([IO.File]::Exists($path) -and ([IO.File]::ReadAllText($path).IndexOf($InstallDir,[StringComparison]::OrdinalIgnoreCase) -ge 0)) { [IO.File]::Delete($path) }
    }
    if ([IO.Directory]::Exists($menu) -and !(@(Get-ChildItem -LiteralPath $menu -Force).Count)) {
        [IO.Directory]::Delete($menu)
    }
    if ($desktopLinkPath -and [IO.File]::Exists($desktopLinkPath) -and (Same-Dir ([SmlSetupNative]::ReadShortcut($desktopLinkPath)[1]) $InstallDir)) {
        [IO.File]::Delete($desktopLinkPath)
    }
    Remove-WindowsRegistration
    [SmlSetupNative]::NotifyShell()
    Write-Host 'Program removed. User data, event packs, host settings, and Yomori preserved.'
    if (!$NonInteractive) { Read-Host '卸载已完成，按回车键关闭窗口' | Out-Null }
    exit 0
}
$package=Split-Path -Parent $PSScriptRoot
$sourceManifest=Join-Path $package 'installer-manifest.json'
$manifest=Read-Manifest $sourceManifest
$portable=Join-Path $package $manifest.portable
if ((Get-Sha256Hex $portable) -ne $manifest.portableSha256) { throw 'Portable checksum mismatch' }
$wantYomori=[bool]$InstallYomori
if (!$NonInteractive -and !$wantYomori) { $wantYomori=(Read-Host '同时自动选择最快线路（Gitee / GitHub）下载并安装 Yomori 2.6.5 绿色版？(Y/n)') -in @('','y','yes','是') }
$work=Join-Path ([IO.Path]::GetTempPath()) ('sml-install-'+[guid]::NewGuid().ToString('N'))
$journal=[Collections.Stack]::new()
function Put-File([string]$From,[string]$To,[switch]$LeafOnlyCheck) {
    if ($LeafOnlyCheck) { Check-LeafNotReparse $To } else { Check-Path $To }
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
    } finally { if ([IO.File]::Exists($stage)) { [IO.File]::Delete($stage) } }
}
function Remove-JournaledFile([string]$Path) {
    if (![IO.File]::Exists($Path)) { return }
    $prior=Join-Path $work ('backup-'+$journal.Count)
    [IO.File]::Copy($Path,$prior)
    [IO.File]::Delete($Path)
    $journal.Push(@{path=$Path; prior=$prior})
}
function Validate-YomoriPin {
    $pin=$manifest.yomori
    if ($pin.available -ne $true -or $pin.version -ne '2.6.5' -or $pin.source -cnotin $yomoriAllowed -or $pin.sha256 -ne $yomoriHash -or ($YomoriVersion -and $YomoriVersion -ne $pin.version) -or ($YomoriSha256 -and $YomoriSha256 -ne $yomoriHash)) {
        throw 'Yomori pin mismatch'
    }
    $pinned=@()
    if ($pin.PSObject.Properties['sources'] -and $pin.sources) {
        foreach ($entry in $pin.sources) {
            if ($entry.url -isnot [string] -or $entry.url -cnotin $yomoriAllowed) { throw 'Yomori pin mismatch' }
            if ($entry.url -cnotin $pinned) { $pinned += $entry.url }
        }
    }
    if ($pin.source -cnotin $pinned) { $pinned += $pin.source }
    if ($YomoriSource -and $YomoriSource -ine 'auto' -and $YomoriSource -ine 'gitee' -and $YomoriSource -ine 'github' -and $YomoriSource -cnotin $yomoriAllowed) {
        throw 'Yomori pin mismatch'
    }
    return ,$pinned
}
function Resolve-YomoriCandidates([string[]]$Pinned) {
    if (!$YomoriSource -or $YomoriSource -ieq 'auto') {
        $ranked=[SmlSetupNative]::RankZipUrls($Pinned, 6000)
        $ordered=@()
        foreach ($row in $ranked) {
            $parts=$row.Split('|')
            $label=if ($parts[0] -eq $yomoriGitee) { 'Gitee' } else { 'GitHub' }
            if ([long]$parts[1] -ge 0) { Write-Host "Yomori mirror probe: $label ($($parts[1]) ms)" }
            else { Write-Host "Yomori mirror probe: $label (unreachable)" }
            $ordered += $parts[0]
        }
        return ,$ordered
    }
    if ($YomoriSource -ieq 'gitee' -or $YomoriSource -ceq $yomoriGitee) { return ,@($yomoriGitee,$yomoriGithub) }
    if ($YomoriSource -ieq 'github' -or $YomoriSource -ceq $yomoriGithub) { return ,@($yomoriGithub,$yomoriGitee) }
    throw 'Yomori pin mismatch'
}
function Add-Yomori {
    $pinned=Validate-YomoriPin
    $dest=Join-Path $env:LOCALAPPDATA 'Yomori'
    Check-Path $dest
    if (Test-Path -LiteralPath $dest) { Write-Host 'Existing Yomori directory left unchanged.'; return }
    $zip=Join-Path $work 'Yomori.zip'
    if ($YomoriPackage) {
        [IO.File]::Copy($YomoriPackage,$zip)
        if ((Get-Sha256Hex $zip) -ne $yomoriHash) { throw 'Yomori SHA-256 mismatch' }
    } else {
        $candidates=Resolve-YomoriCandidates $pinned
        try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch {}
        $ProgressPreference='SilentlyContinue'
        $downloaded=$false
        $errors=@()
        foreach ($url in $candidates) {
            $label=if ($url -eq $yomoriGitee) { 'Gitee' } else { 'GitHub' }
            try {
                if ([IO.File]::Exists($zip)) { [IO.File]::Delete($zip) }
                Write-Host "Downloading Yomori 2.6.5 from $label..."
                Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zip -TimeoutSec 180
                if ((Get-Sha256Hex $zip) -ne $yomoriHash) { throw "Yomori SHA-256 mismatch ($label)" }
                $downloaded=$true
                break
            } catch {
                $errors += "$label`: $($_.Exception.Message)"
                if ([IO.File]::Exists($zip)) { [IO.File]::Delete($zip) }
            }
        }
        if (!$downloaded) { throw ('Yomori download failed: ' + ($errors -join '; ')) }
    }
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
    if (!$NoStartMenuShortcut) {
        foreach ($name in $legacyLinks) {
            $oldLink=Join-Path $menu $name
            if ([IO.File]::Exists($oldLink) -and (Same-Dir ([SmlSetupNative]::ReadShortcut($oldLink)[1]) $InstallDir)) {
                Remove-JournaledFile $oldLink
            }
        }
        foreach ($name in $legacyCmds) {
            $oldCmd=Join-Path $menu $name
            if ([IO.File]::Exists($oldCmd) -and ([IO.File]::ReadAllText($oldCmd).IndexOf($InstallDir,[StringComparison]::OrdinalIgnoreCase) -ge 0)) {
                Remove-JournaledFile $oldCmd
            }
        }
        $psExe=Join-Path $PSHOME 'powershell.exe'
        $psArgs='-NoProfile -ExecutionPolicy Bypass -File "'+(Join-Path $InstallDir 'uninstall.ps1')+'" -Mode Uninstall'
        $menuSpecs=@(
            @{name=$links[0]; target=$exe; args='gui'; desc='护肝酱 · SaveMyLiver 主管理器'; icon=$exe},
            @{name=$links[1]; target=$exe; args='pet'; desc='护肝酱 · SaveMyLiver 桌面宠物'; icon=$exe},
            @{name=$links[2]; target=$psExe; args=$psArgs; desc='卸载 护肝酱 (SaveMyLiver)'; icon=$exe}
        )
        foreach ($spec in $menuSpecs) {
            $staged=Join-Path $work $spec.name
            [SmlSetupNative]::SaveShortcut($staged, $spec.target, $spec.args, $InstallDir, $spec.desc, $spec.icon, 0)
            Put-File $staged (Join-Path $menu $spec.name)
        }
    }
    if (!$NoDesktopShortcut -and $desktopLinkPath) {
        $stagedDesktop=Join-Path $work $desktopLinkName
        [SmlSetupNative]::SaveShortcut($stagedDesktop, $exe, 'gui', $InstallDir, '护肝酱 · SaveMyLiver', $exe, 0)
        Put-File $stagedDesktop $desktopLinkPath -LeafOnlyCheck
    }
    # Optional auto-merge for any detected MCP host configs.
    & $exe install | Out-Null
    if ($LASTEXITCODE) { throw 'MCP registration failed' }
    Write-WindowsRegistration $manifest.version
    [SmlSetupNative]::NotifyShell()
} catch {
    $failure=$_
    while ($journal.Count) {
        $entry=$journal.Pop()
        try {
            if ($entry.ContainsKey('directory')) { [IO.Directory]::Move($entry.path,$entry.prior) }
            elseif ($entry.prior) { [IO.File]::Copy($entry.prior,$entry.path,$true) }
            else { if ([IO.File]::Exists($entry.path)) { [IO.File]::Delete($entry.path) } }
        } catch { $keep=$true; Write-Warning "Rollback incomplete: $($entry.path); backups: $work" }
    }
    throw $failure
} finally {
    if (!$keep -and [IO.Directory]::Exists($work) -and (Split-Path $work -Leaf) -match '^sml-install-[0-9a-f]{32}$') { [IO.Directory]::Delete($work,$true) }
}
Write-Host "Installed to $InstallDir. Any MCP host can run '$exe mcp' (run 'savemyliver.exe mcp-config all' for config snippets)."
