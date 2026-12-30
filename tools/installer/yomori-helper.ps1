[CmdletBinding()]
param(
    [ValidateSet('Probe', 'Extract', 'StopRunning', 'CheckIdle')][string]$Action,
    [string]$OutFile,
    [string]$ZipPath,
    [string]$DestDir,
    [string]$TargetExe,
    [switch]$PreserveHistory
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$yomoriGitee = 'https://gitee.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip'
$yomoriGithub = 'https://github.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip'
$yomoriHash = '9ddff66f2d38a7d544a40f6b5955eef31fcb406a41265ec235aa8e5842875d4d'

function Test-ExeLocked([string]$Path) {
    if (![IO.File]::Exists($Path)) { return $false }
    try {
        $fs = [IO.File]::Open($Path, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
        $fs.Dispose()
        return $false
    } catch {
        return $true
    }
}

if ($Action -eq 'CheckIdle') {
    if (!$TargetExe -or ![IO.File]::Exists($TargetExe) -or (Test-ExeLocked $TargetExe)) { exit 1 }
    $root = Split-Path -Parent $TargetExe
    if (Test-Path -LiteralPath (Join-Path $root 'runs\rust-daily\update-pending.json')) { exit 1 }
    if (!$PreserveHistory) {
        foreach ($marker in 'STOP','runs\rust-daily\pending.json','runs\daily\pending-scope.json') {
            if (Test-Path -LiteralPath (Join-Path $root $marker)) { exit 1 }
        }
        foreach ($pattern in 'runs\rust-daily\input*.pending','runs\patrol\*.json') {
            if (Test-Path -Path (Join-Path ([WildcardPattern]::Escape($root)) $pattern)) { exit 1 }
        }
    } else {
        # Only a coordinated manual update can keep historical records. An active
        # MCP, patrol worker or manager must have released the old executable.
        foreach ($lock in 'activity.lock','drain.lock') {
            $path = Join-Path $root ('updates\' + $lock)
            if (![IO.File]::Exists($path)) { exit 1 }
            $f = [IO.File]::Open($path,'Open','ReadWrite',([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
            try {
                try { $f.Lock(0,1) } catch [IO.IOException] {
                    if (($_.Exception.HResult -band 65535) -ne 33) { throw }
                    continue
                }
                $f.Unlock(0,1)
                exit 1
            } finally { $f.Dispose() }
        }
    }
    if ([Diagnostics.Process]::GetProcessesByName('Yomori').Length -gt 0 -and $env:SML_QUEUE_IDLE -ne '1') { exit 1 }
    exit 0
}

if ($Action -eq 'StopRunning') {
    if (!$TargetExe -or ![IO.File]::Exists($TargetExe)) { exit 0 }
    $targetFull = [IO.Path]::GetFullPath($TargetExe)
    if (!(Test-ExeLocked $targetFull)) { exit 0 }

    $procs = Get-CimInstance Win32_Process -Filter "Name='savemyliver.exe'" -ErrorAction SilentlyContinue
    foreach ($p in $procs) {
        $path = $p.ExecutablePath
        if (!$path) { continue }
        try {
            if ([IO.Path]::GetFullPath($path) -ieq $targetFull) {
                $procObj = Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue
                if ($procObj) {
                    if ($procObj.MainWindowHandle -ne [IntPtr]::Zero) {
                        [void]$procObj.CloseMainWindow()
                        [void]$procObj.WaitForExit(2000)
                    }
                    if (!$procObj.HasExited) {
                        Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue
                    }
                }
            }
        } catch {}
    }

    for ($i = 0; $i -lt 25; $i++) {
        if (!(Test-ExeLocked $targetFull)) { exit 0 }
        Start-Sleep -Milliseconds 200
    }
    exit 5
}

if ($Action -eq 'Probe') {
    if (!('SmlYomoriProbe' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Net;
using System.Threading.Tasks;

public static class SmlYomoriProbe {
    public static long Probe(string url, int timeoutMs) {
        try { ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12; } catch {}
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

    public static string[] Rank(string[] urls, int timeoutMs) {
        var tasks = new Task<long>[urls.Length];
        for (int i = 0; i < urls.Length; i++) {
            string u = urls[i];
            tasks[i] = Task.Run(() => Probe(u, timeoutMs));
        }
        Task.WaitAll(tasks);
        var items = new List<Tuple<long, int, string>>();
        for (int i = 0; i < urls.Length; i++) {
            long ms = tasks[i].Result;
            items.Add(Tuple.Create(ms >= 0 ? ms : long.MaxValue, i, urls[i]));
        }
        items.Sort((a, b) => {
            int c = a.Item1.CompareTo(b.Item1);
            return c != 0 ? c : a.Item2.CompareTo(b.Item2);
        });
        var result = new string[items.Count];
        for (int i = 0; i < items.Count; i++) {
            result[i] = items[i].Item3;
        }
        return result;
    }
}
'@
    }
    $ranked = [SmlYomoriProbe]::Rank([string[]]@($yomoriGitee, $yomoriGithub), 6000)
    $utf8NoBom = [Text.UTF8Encoding]::new($false)
    [IO.File]::WriteAllLines($OutFile, $ranked, $utf8NoBom)
    exit 0
}

if ($Action -eq 'Extract') {
    if (!$ZipPath -or ![IO.File]::Exists($ZipPath)) { throw 'Missing Yomori ZIP archive' }
    if (!$DestDir) { throw 'Missing Yomori destination directory' }
    $DestDir = [IO.Path]::GetFullPath($DestDir).TrimEnd('\')
    if (Test-Path -LiteralPath $DestDir) { exit 0 }

    for ($p = $DestDir; $p; $p = [IO.Path]::GetDirectoryName($p)) {
        if ([IO.File]::Exists($p) -or [IO.Directory]::Exists($p)) {
            if ([IO.File]::GetAttributes($p) -band [IO.FileAttributes]::ReparsePoint) {
                throw "Linked path refused: $p"
            }
        }
    }

    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($ZipPath)
    try {
        $actual = ([BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '').ToLowerInvariant())
    } finally {
        $stream.Dispose()
        $sha.Dispose()
    }
    if ($actual -ne $yomoriHash) { throw 'Yomori SHA-256 mismatch' }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $unpack = Join-Path ([IO.Path]::GetTempPath()) ('sml-yomori-' + [guid]::NewGuid().ToString('N'))
    try {
        [void][IO.Directory]::CreateDirectory($unpack)
        [IO.Compression.ZipFile]::ExtractToDirectory($ZipPath, $unpack)
        $folder = Join-Path $unpack 'Yomori-winui3-2.6.5-x64'
        foreach ($req in @('Yomori.exe', 'agent-rust/Yomori.Agent.exe', 'LICENSE.txt')) {
            if (![IO.File]::Exists((Join-Path $folder $req))) {
                throw 'Incomplete Yomori ZIP'
            }
        }
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($DestDir))
        [IO.Directory]::Move($folder, $DestDir)
    } finally {
        if ([IO.Directory]::Exists($unpack)) {
            [IO.Directory]::Delete($unpack, $true)
        }
    }
    exit 0
}
