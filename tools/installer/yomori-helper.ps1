[CmdletBinding()]
param(
    [ValidateSet('StopRunning', 'CheckIdle')][string]$Action,
    [string]$TargetExe,
    [switch]$PreserveHistory
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest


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
    if (!$PreserveHistory -and (Test-Path -LiteralPath (Join-Path $root 'STOP'))) { exit 1 }
    # History is not a running process. Retain it under the same coordinated
    # activity/drain handoff for either update mode, without resolving it.
    $coordinated = $PreserveHistory.IsPresent
    foreach ($pattern in 'runs\rust-daily\input*.pending','runs\patrol\*.json','runs\rust-daily\pending.json','runs\daily\pending-scope.json') {
        if (Test-Path -Path (Join-Path ([WildcardPattern]::Escape($root)) $pattern)) { $coordinated = $true }
    }
    if ($coordinated) {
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
