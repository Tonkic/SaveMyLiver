# Verifies the extracted, relocated portable release with no source on sys.path.
[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$Archive)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
$Archive = (Resolve-Path -LiteralPath $Archive).Path
$expected = (Get-Content -LiteralPath "$Archive.sha256" -Raw).Trim().Split(" ")[0]
if ($expected -notmatch '^[0-9a-f]{64}$' -or (Get-FileHash $Archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $expected) {
    throw "ZIP SHA-256 mismatch."
}
$work = Join-Path ([System.IO.Path]::GetTempPath()) "sml-$([guid]::NewGuid().ToString("N").Substring(0,8))"
$payload = Join-Path $work "程序 中文目录"
$data = Join-Path $work "用户 数据"
$cwd = Join-Path $work "非源码 工作目录"
New-Item -ItemType Directory -Path $data, $cwd -Force | Out-Null
$envNames = @("PATH", "LOCALAPPDATA", "SAVEMYLIVER_HOME", "SAVEMYLIVER_RESOURCE_ROOT", "PI_CODING_AGENT_DIR", "PYTHONPATH", "PYTHONHOME", "PYTHONDONTWRITEBYTECODE")
$oldEnv = @{}
$oldOutputEncoding = [Console]::OutputEncoding
foreach ($name in $envNames) { $oldEnv[$name] = [Environment]::GetEnvironmentVariable($name) }
try {
    Expand-Archive -LiteralPath $Archive -DestinationPath $payload
    $python = Join-Path $payload "runtime/python.exe"
    # Exclude build tools from command resolution, including external Python and Git.
    $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
    $env:SAVEMYLIVER_HOME = $data
    $env:SAVEMYLIVER_RESOURCE_ROOT = Join-Path $payload "resources"
    Remove-Item Env:PYTHONPATH, Env:PYTHONHOME, Env:PYTHONDONTWRITEBYTECODE -ErrorAction SilentlyContinue
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    Push-Location $cwd
    try {
        & $python -X utf8 -B "$PSScriptRoot/windows_bundle.py" verify --payload $payload
        & $python -X utf8 -B "$PSScriptRoot/smoke_runtime.py" --payload $payload
        & $python -X utf8 -B "$PSScriptRoot/windows_bundle.py" verify --payload $payload

        # Separately exercise the same script distributed to users, using the
        # verified local ZIP. No online install and no real host configuration.
        $env:LOCALAPPDATA = Join-Path $work "安装 资料"
        $homePath = Join-Path $env:LOCALAPPDATA "SaveMyLiver"
        $piProfile = Join-Path $work "测试 Pi 配置"
        $env:PI_CODING_AGENT_DIR = $piProfile
        Remove-Item Env:SAVEMYLIVER_HOME, Env:SAVEMYLIVER_RESOURCE_ROOT -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Path $piProfile, (Join-Path $homePath "local") -Force | Out-Null
        $sentinel = Join-Path $homePath "local/keep.txt"
        "keep-user-data" | Set-Content -Encoding ascii -LiteralPath $sentinel
        $mcp = Join-Path $piProfile "mcp.json"
        $settings = Join-Path $piProfile "settings.json"
        '{"mcpServers":{"other":{"command":"untouched"}}}' | Set-Content -Encoding ascii -LiteralPath $mcp
        '{"defaultModel":"untouched","skills":["untouched"]}' | Set-Content -Encoding ascii -LiteralPath $settings
        $installer = Join-Path $PSScriptRoot "../Install-SaveMyLiver.ps1"
        $installArgs = @{ZipPath = $Archive; Sha256 = $expected; ConfigurePi = $true; PiAgentDir = $piProfile}
        & $installer @installArgs
        $programHome = Join-Path $env:LOCALAPPDATA "Programs/SaveMyLiver"
        $pointer = Join-Path $programHome "current.json"
        $selected = Get-Content -LiteralPath $pointer -Raw | ConvertFrom-Json
        $current = Join-Path $programHome "packages/$($selected.package)"
        $installedPython = Join-Path $current "runtime/python.exe"

        # Keep these exact invocations aligned with docs/windows-desktop.md.
        # Do not supply -B, -X utf8 or a runtime resource/home override here.
        $doctor = & $installedPython -m savemyliver.commands.product doctor --json --probe-yomori | ConvertFrom-Json
        $demo = & $installedPython -m savemyliver.commands.product demo | ConvertFrom-Json
        if ($null -eq $doctor -or -not $doctor.resources_ready -or $doctor.pi_status -ne "registered" -or
            $doctor.home -ne $homePath -or $demo.status -ne "succeeded" -or
            $demo.mode -ne "simulation" -or $demo.input_sent) {
            throw "The documented installed doctor and simulation commands did not pass."
        }
        if (Get-ChildItem -LiteralPath $current -Recurse -File -Filter "*.pyc" | Select-Object -First 1) {
            throw "The documented commands wrote bytecode into the immutable installation."
        }
        & $installer @installArgs

        # The same installation may wire multiple Pi profiles. Both keep
        # distinct unrelated settings when uninstalled without a profile flag.
        $secondProfile = Join-Path $work "另一个 Pi 配置"
        New-Item -ItemType Directory -Path $secondProfile | Out-Null
        $secondMcp = Join-Path $secondProfile "mcp.json"
        $secondSettings = Join-Path $secondProfile "settings.json"
        '{"mcpServers":{"other":{"command":"second"}}}' | Set-Content -Encoding ascii -LiteralPath $secondMcp
        '{"defaultModel":"second","skills":["second"]}' | Set-Content -Encoding ascii -LiteralPath $secondSettings
        & $installer -ZipPath $Archive -Sha256 $expected -ConfigurePi -PiAgentDir $secondProfile
        $secondConfig = Get-Content -Encoding UTF8 -Raw -LiteralPath $secondMcp | ConvertFrom-Json
        $secondPrefs = Get-Content -Encoding UTF8 -Raw -LiteralPath $secondSettings | ConvertFrom-Json
        if ($secondConfig.mcpServers.savemyliver.command -ne $installedPython -or
            $secondConfig.mcpServers.other.command -ne "second" -or
            $secondPrefs.defaultModel -ne "second" -or "second" -notin $secondPrefs.skills -or
            @($secondPrefs.skills).Count -ne 5) {
            throw "Installing another Pi profile changed unrelated configuration or did not register."
        }

        # A real corrupted file must be rejected by reinstall and restored by -Repair.
        $fixture = Join-Path $current "resources/skills/savemyliver-event/SKILL.md"
        $originalHash = (Get-FileHash -LiteralPath $fixture -Algorithm SHA256).Hash
        Add-Content -LiteralPath $fixture -Value "fixture for installer integrity test" -Encoding utf8
        $rejected = $false
        try { & $installer @installArgs }
        catch {
            if ($_.Exception.Message -notlike "Installed file failed integrity verification:*") { throw }
            $rejected = $true
        }
        if (-not $rejected) { throw "Reinstall did not reject an altered installed file." }
        & $installer @installArgs -Repair
        if ((Get-FileHash -LiteralPath $fixture -Algorithm SHA256).Hash -ne $originalHash) {
            throw "Repair did not restore the immutable installation."
        }
        $config = Get-Content -Encoding UTF8 -Raw -LiteralPath $mcp | ConvertFrom-Json
        $prefs = Get-Content -Encoding UTF8 -Raw -LiteralPath $settings | ConvertFrom-Json
        if ($config.mcpServers.other.command -ne "untouched" -or
            (Get-Content -Encoding UTF8 -Raw -LiteralPath $sentinel).Trim() -ne "keep-user-data" -or
            $prefs.defaultModel -ne "untouched" -or "untouched" -notin $prefs.skills -or
            @($prefs.skills).Count -ne 5) {
            throw "Installation/repair modified unrelated Pi configuration or user data."
        }
        if ($config.mcpServers.savemyliver.command -ne $installedPython -or $selected.sha256 -ne $expected) {
            throw "Pi is not wired to the verified installed runtime."
        }
        & $installedPython -X utf8 -B "$PSScriptRoot/smoke_runtime.py" --pi-config $mcp
        & $installer -Uninstall
        $config = Get-Content -Encoding UTF8 -Raw -LiteralPath $mcp | ConvertFrom-Json
        $prefs = Get-Content -Encoding UTF8 -Raw -LiteralPath $settings | ConvertFrom-Json
        if ((Test-Path -LiteralPath $pointer) -or (Test-Path -LiteralPath $current) -or
            -not (Test-Path -LiteralPath $sentinel) -or
            $config.mcpServers.other.command -ne "untouched" -or $config.mcpServers.PSObject.Properties["savemyliver"] -or
            $prefs.defaultModel -ne "untouched" -or @($prefs.skills).Count -ne 1 -or
            $prefs.skills[0] -ne "untouched") {
            throw "Uninstall left a managed Pi entry or removed unrelated data."
        }
        $secondConfig = Get-Content -Encoding UTF8 -Raw -LiteralPath $secondMcp | ConvertFrom-Json
        $secondPrefs = Get-Content -Encoding UTF8 -Raw -LiteralPath $secondSettings | ConvertFrom-Json
        if ($secondConfig.mcpServers.PSObject.Properties["savemyliver"] -or
            $secondConfig.mcpServers.other.command -ne "second" -or
            $secondPrefs.defaultModel -ne "second" -or @($secondPrefs.skills).Count -ne 1 -or
            $secondPrefs.skills[0] -ne "second") {
            throw "Plain uninstall did not clean all owned Pi profiles or changed unrelated data."
        }
    } finally {
        Pop-Location
    }
} finally {
    [Console]::OutputEncoding = $oldOutputEncoding
    foreach ($name in $envNames) { [Environment]::SetEnvironmentVariable($name, $oldEnv[$name]) }
    Remove-Item -LiteralPath $work -Recurse -Force
}
