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
$work = Join-Path ([System.IO.Path]::GetTempPath()) "SaveMyLiver-smoke-$([guid]::NewGuid())"
$payload = Join-Path $work "程序 中文目录"
$data = Join-Path $work "用户 数据"
$cwd = Join-Path $work "非源码 工作目录"
New-Item -ItemType Directory -Path $data, $cwd -Force | Out-Null
$envNames = @("PATH", "SAVEMYLIVER_HOME", "SAVEMYLIVER_RESOURCE_ROOT", "PYTHONPATH", "PYTHONHOME")
$oldEnv = @{}
foreach ($name in $envNames) { $oldEnv[$name] = [Environment]::GetEnvironmentVariable($name) }
try {
    Expand-Archive -LiteralPath $Archive -DestinationPath $payload
    $python = Join-Path $payload "runtime/python.exe"
    # Exclude build tools from command resolution, including external Python and Git.
    $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
    $env:SAVEMYLIVER_HOME = $data
    $env:SAVEMYLIVER_RESOURCE_ROOT = Join-Path $payload "resources"
    Remove-Item Env:PYTHONPATH, Env:PYTHONHOME -ErrorAction SilentlyContinue
    Push-Location $cwd
    try {
        & $python -X utf8 -B "$PSScriptRoot/windows_bundle.py" verify --payload $payload
        & $python -X utf8 -B "$PSScriptRoot/smoke_runtime.py" --payload $payload
        & $python -X utf8 -B "$PSScriptRoot/windows_bundle.py" verify --payload $payload
    } finally {
        Pop-Location
    }
} finally {
    foreach ($name in $envNames) { [Environment]::SetEnvironmentVariable($name, $oldEnv[$name]) }
    Remove-Item -LiteralPath $work -Recurse -Force
}
