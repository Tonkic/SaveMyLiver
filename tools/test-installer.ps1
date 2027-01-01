[CmdletBinding()]
param([string]$InstallerZip='', [string]$YomoriPackage='')
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if (!$InstallerZip) { $InstallerZip=Join-Path $PSScriptRoot '..\dist\SaveMyLiver-windows-x64-installer.zip' }
$InstallerZip=(Resolve-Path -LiteralPath $InstallerZip).Path
$setup=Join-Path (Split-Path $InstallerZip) 'SaveMyLiver-Setup.exe'
function Assert([bool]$Condition,[string]$Message) { if (!$Condition) { throw $Message } }
function Invoke-Setup([string]$Executable,[string[]]$Arguments) {
    $p = Start-Process -FilePath $Executable -ArgumentList $Arguments -Wait -PassThru -NoNewWindow
    return $p.ExitCode
}
$base=if ($env:PI_SCRATCH_DIR) { $env:PI_SCRATCH_DIR } else { [IO.Path]::GetTempPath() }
$root=Join-Path $base ('sml-test-'+[guid]::NewGuid().ToString('N'))
$profileRoot=Join-Path $root 'profile'
$localRoot=Join-Path $root 'local'
$appRoot=Join-Path $root 'roaming'
$install=Join-Path $root '中文 路径'
$yomori=Join-Path $localRoot 'Yomori'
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
    $directMl=Join-Path $install 'DirectML.dll'
    $uninstaller=Join-Path $install 'unins000.exe'
    $baseArgs=@('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/NOICONS','/TASKS=""','/SKIPREG=1',"/DIR=`"$install`"","/YOMORIDIR=`"$yomori`"")

    # 1. Fresh isolated install into CJK path with spaces + PI MCP auto-registration.
    $code = Invoke-Setup $setup $baseArgs
    Assert ($code -eq 0 -and [IO.File]::Exists($exe) -and [IO.File]::Exists($directMl) -and [IO.File]::Exists($uninstaller) -and !(Test-Path $yomori)) "standalone Inno setup failed (exit $code)"
    $extraExe = Get-ChildItem -LiteralPath $install -File -Filter '*.exe' -Recurse | Where-Object { $_.FullName -notin @($exe,$uninstaller) }
    Assert (!$extraExe) 'unexpected bundled executable in clean install'
    Assert ([IO.File]::Exists((Join-Path $install 'docs\session-backends.md'))) 'session guide missing'
    $helpText = & $exe --help | Out-String
    Assert ($LASTEXITCODE -eq 0 -and $helpText.Contains('native-window-agent') -and $helpText.Contains('native-automation-agent')) 'native agent entry points missing'
    $pi=[IO.File]::ReadAllText($config)
    $servers=($pi|ConvertFrom-Json).mcpServers
    Assert ($servers.other.command -eq 'keep' -and $servers.savemyliver.custom -eq 42 -and $servers.savemyliver.command -eq $exe) 'PI merge failed'

    # 2. Verify installed binary serves MCP tools cleanly.
    $reply='{"jsonrpc":"2.0","id":1,"method":"tools/list"}' | & $exe mcp | ConvertFrom-Json
    Assert ('event_record' -in $reply.result.tools.name -and 'game_observe' -in $reply.result.tools.name -and 'game_wait' -in $reply.result.tools.name) 'MCP discovery failed'
    Assert ('demonstration' -in $reply.result.tools.name) 'Offline demonstration MCP tool missing'
    Assert ('daily_update' -in $reply.result.tools.name) 'daily_update MCP tool missing'
    $helpReply='{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"daily_update","arguments":{"action":"help","topic":"apply"}}}' | & $exe mcp | ConvertFrom-Json
    $detail=$helpReply.result.structuredContent
    Assert ($detail.topic -eq 'apply' -and 'digest' -in $detail.required -and 'confirm_update' -in $detail.required) 'Offline daily_update help failed'
    $runHelp='{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"script_run","arguments":{"action":"help"}}}' | & $exe mcp | ConvertFrom-Json
    Assert ($runHelp.result.structuredContent.offline -eq $true -and $runHelp.result.structuredContent.wait_events) 'Offline script_run help missing'
    $adminTool = $reply.result.tools | Where-Object name -eq 'admin_state'
    Assert ('input_resolve' -in $adminTool.inputSchema.properties.action.enum) 'Per-channel input recovery missing'
    $skill=Join-Path $install '.agents\skills\savemyliver\SKILL.md'
    Assert ([IO.File]::Exists($skill) -and [IO.File]::ReadAllText($skill).Contains('daily_update')) 'Daily update Skill missing'
    if ($env:SML_DEV_VERSION) {
        $version = $env:SML_DEV_VERSION
        Assert ((& $exe --version) -ceq "SaveMyLiver $version (Rust)") 'CLI version mismatch'
        Assert ((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ceq $version) 'Windows product version mismatch'
        $hello = '{"jsonrpc":"2.0","id":2,"method":"initialize","params":{}}' | & $exe mcp | ConvertFrom-Json
        Assert ($hello.result.serverInfo.version -ceq $version) 'MCP version mismatch'
        Write-Output "Installed beta version verified: $version"
    }

    # 3. Verify corrupted MCP JSON surfaces non-zero exit code without losing user data.
    $sample=Join-Path $install 'event_packs\reuse\graph.json'
    $readme=Join-Path $install 'README.md'
    $piLocal=Join-Path $install '.pi\mcp.json'
    $preferences = Join-Path $env:SML_HOME 'local'
    [void][IO.Directory]::CreateDirectory($preferences)
    $sessionChoice = Join-Path $preferences 'desktop_session.json'
    $updateChannel = Join-Path $preferences 'update-channel.json'
    [IO.File]::WriteAllText($sessionChoice,'"yomori"')
    [IO.File]::WriteAllText($updateChannel,'"beta"')
    [IO.File]::WriteAllText($sample,'preserve')
    [IO.File]::WriteAllText($readme,'old')
    [IO.File]::WriteAllText($piLocal,'{"preserve":true}')
    [IO.File]::WriteAllText($config,'{')
    $badMcpCode = Invoke-Setup $setup $baseArgs
    Assert ($badMcpCode -ne 0 -and [IO.File]::ReadAllText($config) -eq '{' -and [IO.File]::ReadAllText($sample) -eq 'preserve') "expected non-zero exit on invalid MCP JSON (got $badMcpCode)"

    # 4. Verify upgrade stops a running savemyliver.exe in the target directory, replaces program files, and preserves sample packs & .pi/mcp.json.
    [IO.File]::WriteAllText($config,$pi)
    [IO.File]::WriteAllText($readme,'old')
    $psi = [Diagnostics.ProcessStartInfo]::new($exe, 'mcp')
    $psi.WorkingDirectory = $install
    $psi.UseShellExecute = $false
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.CreateNoWindow = $true
    $runningMcp = [Diagnostics.Process]::Start($psi)
    try {
        Start-Sleep -Milliseconds 300
        Assert (!$runningMcp.HasExited) 'test MCP process exited prematurely'
        $updateArgs = $baseArgs + @('/SMLUPDATE=1','/NOCLOSEAPPLICATIONS')
        $blocked = Invoke-Setup $setup $updateArgs
        Assert ($blocked -ne 0 -and !$runningMcp.HasExited -and [IO.File]::ReadAllText($readme) -eq 'old') 'automatic update interrupted MCP'
        # A package path alone opts in, but a bad digest must fail before stopping the current version.
        $badShaCode = Invoke-Setup $setup ($baseArgs + @("/YOMORIPACKAGE=`"$InstallerZip`""))
        Assert ($badShaCode -ne 0 -and !$runningMcp.HasExited -and !(Test-Path -LiteralPath $yomori)) 'invalid Yomori package accepted or interrupted MCP'
        $upgradeCode = Invoke-Setup $launcher $baseArgs
        Assert ($upgradeCode -eq 0 -and $runningMcp.HasExited -and [IO.File]::ReadAllText($readme) -ne 'old' -and [IO.File]::ReadAllText($sample) -eq 'preserve' -and [IO.File]::ReadAllText($piLocal) -eq '{"preserve":true}' -and [IO.File]::ReadAllText($config) -ceq $pi) "locked-exe upgrade failed (exit $upgradeCode)"
        Assert (!(Test-Path -LiteralPath $yomori)) 'silent upgrade imported Yomori without consent'
    } finally {
        if ($runningMcp -and !$runningMcp.HasExited) {
            try { $runningMcp.Kill() } catch {}
        }
        if ($runningMcp) { $runningMcp.Dispose() }
    }

    $stopFile = Join-Path $install 'STOP'
    [IO.File]::WriteAllText($stopFile,'STOP')
    Assert ((Invoke-Setup $setup $updateArgs) -ne 0) 'automatic update ignored STOP'
    $manualArgs = $updateArgs + @('/SMLMANUAL=1')
    $pending = Join-Path $install 'runs\rust-daily\input.test.pending'
    [void][IO.Directory]::CreateDirectory((Split-Path $pending))
    [IO.File]::WriteAllText($pending,'unchanged evidence')
    Assert ((Invoke-Setup $setup $manualArgs) -ne 0) 'manual update missing coordinated locks was allowed'
    $lockDir = Join-Path $install 'updates'
    [void][IO.Directory]::CreateDirectory($lockDir)
    $activity = [IO.File]::Open((Join-Path $lockDir 'activity.lock'),'OpenOrCreate','ReadWrite','ReadWrite')
    $drain = [IO.File]::Open((Join-Path $lockDir 'drain.lock'),'OpenOrCreate','ReadWrite','ReadWrite')
    try {
        $activity.Lock(0,1)
        $drain.Lock(0,1)
        Assert ((Invoke-Setup $setup $manualArgs) -eq 0) 'manual update blocked by historical records'
        Assert ([IO.File]::ReadAllText($stopFile) -ceq 'STOP' -and [IO.File]::ReadAllText($pending) -ceq 'unchanged evidence') 'manual update altered history'
        Assert ((Invoke-Setup $setup $updateArgs) -ne 0) 'automatic update ignored STOP during handoff'
        Remove-Item -LiteralPath $stopFile
        Assert ((Invoke-Setup $setup $updateArgs) -eq 0) 'coordinated automatic update blocked by historical input'
        Assert ([IO.File]::ReadAllText($pending) -ceq 'unchanged evidence') 'automatic update altered history'
        $updatePending = Join-Path (Split-Path $pending) 'update-pending.json'
        [IO.File]::WriteAllText($updatePending,'{}')
        Assert ((Invoke-Setup $setup $manualArgs) -ne 0) 'manual update ignored outstanding configuration change'
        Assert ((Invoke-Setup $setup $updateArgs) -ne 0) 'automatic update ignored outstanding configuration change'
        Remove-Item -LiteralPath $updatePending
    } finally {
        $drain.Dispose()
        $activity.Dispose()
    }
    Assert ((Invoke-Setup $setup $updateArgs) -ne 0) 'history was accepted without coordinated locks'
    Remove-Item -LiteralPath $pending
    [IO.File]::WriteAllText($config,'{}')
    $updated = Invoke-Setup $setup $updateArgs
    Assert ($updated -eq 0 -and [IO.File]::ReadAllText($config) -ceq '{}') 'idle update failed or rewrote MCP config'
    # Even stale install switches must not request an optional component during a coordinated update.
    $updated = Invoke-Setup $setup ($updateArgs + @('/INSTALLYOMORI',"/YOMORIPACKAGE=`"$InstallerZip`""))
    Assert ($updated -eq 0 -and !(Test-Path -LiteralPath $yomori) -and [IO.File]::ReadAllText($config) -ceq '{}') 'update processed optional install arguments'
    Assert ([IO.File]::ReadAllText($sessionChoice) -ceq '"yomori"' -and [IO.File]::ReadAllText($updateChannel) -ceq '"beta"') 'upgrade changed session or update channel'
    [IO.File]::WriteAllText($config,$pi)

    # Default-layout MCP: cancellation preserves the server, a committed drain releases it.
    # Never touch a real host, channel, task or game; use only JSON-RPC ping.
    $isolated = Join-Path $localRoot 'SaveMyLiver'
    $locks = Join-Path $isolated 'updates'
    [void][IO.Directory]::CreateDirectory($locks)
    Copy-Item -LiteralPath $exe,$directMl,$uninstaller -Destination $isolated
    $psi.FileName = Join-Path $isolated 'savemyliver.exe'
    $psi.WorkingDirectory = $isolated
    $psi.EnvironmentVariables['SML_HOME'] = $isolated
    function Ping-Server($server) {
        $server.StandardInput.WriteLine('{"jsonrpc":"2.0","id":3,"method":"ping"}')
        $server.StandardInput.Flush()
        $read = $server.StandardOutput.ReadLineAsync()
        Assert ($read.Wait(10000) -and $read.Result) 'MCP ping timed out'
        return ($read.Result | ConvertFrom-Json)
    }
    $server = [Diagnostics.Process]::Start($psi)
    try {
        Assert ((Ping-Server $server).id -eq 3) 'initial ping failed'
        $activity = [IO.File]::Open((Join-Path $locks 'activity.lock'),'Open','ReadWrite','ReadWrite')
        $drain = [IO.File]::Open((Join-Path $locks 'drain.lock'),'Open','ReadWrite','ReadWrite')
        try {
            $activity.Lock(0,1)
            Assert ((Ping-Server $server).error.code -eq -32000) 'request entered during switch'
            $activity.Unlock(0,1)
            Assert ($null -ne (Ping-Server $server).result) 'cancelled update disrupted MCP'
            $activity.Lock(0,1)
            $drain.Lock(0,1)
            Assert ($server.WaitForExit(10000) -and $server.ExitCode -eq 0) 'idle MCP did not retire'
        } finally { $drain.Dispose(); $activity.Dispose() }
        $server.Dispose()
        $server = [Diagnostics.Process]::Start($psi)
        Assert ($null -ne (Ping-Server $server).result) 'MCP reconnect failed'
    } finally {
        if (!$server.HasExited) { $server.StandardInput.Close(); Assert ($server.WaitForExit(10000)) 'MCP did not close' }
        $server.Dispose()
    }

    # 5. A disabled switch overrides a package path. Explicit opt-in still checks mirror pins.
    $badSource = '/YOMORISOURCE=https://example.invalid/yomori.zip'
    $skipCode = Invoke-Setup $setup ($baseArgs + @('/INSTALLYOMORI=0',$badSource,"/YOMORIPACKAGE=`"$InstallerZip`""))
    Assert ($skipCode -eq 0 -and !(Test-Path -LiteralPath $yomori)) 'disabled Yomori switch triggered import'
    $badPinCode = Invoke-Setup $setup ($baseArgs + @('/INSTALLYOMORI',$badSource))
    Assert ($badPinCode -ne 0 -and !(Test-Path $yomori)) "unpinned Yomori source accepted (exit $badPinCode)"

    # 6. Verify optional offline Yomori import or existing Yomori preservation.
    if ($YomoriPackage) {
        $impCode = Invoke-Setup $setup ($baseArgs + @('/INSTALLYOMORI',"/YOMORIPACKAGE=`"$YomoriPackage`""))
        Assert ($impCode -eq 0 -and [IO.File]::Exists((Join-Path $yomori 'Yomori.exe'))) "verified upstream import failed (exit $impCode)"
    } else {
        [void][IO.Directory]::CreateDirectory($yomori)
    }
    $marker=Join-Path $yomori 'config.json'
    [IO.File]::WriteAllText($marker,'keep')
    $keepCode = Invoke-Setup $setup ($baseArgs + @('/INSTALLYOMORI',$badSource))
    Assert ($keepCode -eq 0 -and [IO.File]::ReadAllText($marker) -eq 'keep') "existing Yomori modified (exit $keepCode)"

    # 7. Verify native Inno Setup uninstaller removes program files while preserving user data, packs, PI config, and Yomori.
    $uninsCode = Invoke-Setup $uninstaller @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART')
    Assert ($uninsCode -eq 0 -and ![IO.File]::Exists($exe) -and ![IO.File]::Exists($directMl)) "native uninstaller failed (exit $uninsCode)"
    Assert ([IO.File]::ReadAllText($sample) -eq 'preserve' -and [IO.File]::ReadAllText($piLocal) -eq '{"preserve":true}' -and [IO.File]::ReadAllText($config) -ceq $pi -and [IO.File]::Exists($marker)) 'user data lost after uninstall'
    Assert ([IO.File]::ReadAllText($sessionChoice) -ceq '"yomori"' -and [IO.File]::ReadAllText($updateChannel) -ceq '"beta"') 'uninstall changed session or update channel'

    Write-Output 'installer isolated acceptance OK'
} finally {
    foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key,$saved[$key]) }
    if ((Split-Path $root -Leaf) -match '^sml-test-[a-f0-9]{32}$' -and (Split-Path $root) -eq $base.TrimEnd('\')) {
        for ($try = 0; $try -lt 10 -and (Test-Path -LiteralPath $root); $try++) {
            try {
                Get-ChildItem -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue | ForEach-Object {
                    try { $_.Attributes = 'Normal' } catch {}
                }
                Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction Stop
            } catch {
                Start-Sleep -Milliseconds 300
            }
        }
    }
}
