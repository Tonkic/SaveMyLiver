# Isolated acceptance test for the generated user-level installer.
[CmdletBinding()]
param(
    [string]$InstallerZip = ''
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ([string]::IsNullOrWhiteSpace($InstallerZip)) { $InstallerZip = Join-Path $PSScriptRoot '..\dist\SaveMyLiver-windows-x64-installer.zip' }
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw $Message } }
$root = Join-Path ([IO.Path]::GetTempPath()) ('savemyliver-installer-test-' + [guid]::NewGuid().ToString('N'))
$profileRoot = Join-Path $root 'profile'
$localRoot = Join-Path $root 'localappdata'
$appRoot = Join-Path $root 'appdata'
$install = Join-Path $root 'installed path 非ASCII'
try {
    Assert (Test-Path -LiteralPath $InstallerZip -PathType Leaf) "installer ZIP not found: $InstallerZip"
    New-Item -ItemType Directory -Force -Path $root,$profileRoot,$localRoot,$appRoot | Out-Null
    Expand-Archive -LiteralPath $InstallerZip -DestinationPath $root -Force
    $package = Join-Path $root 'SaveMyLiver-windows-x64-installer'
    $script = Join-Path $package 'tools\install-windows.ps1'
    $env:USERPROFILE = $profileRoot
    $env:LOCALAPPDATA = $localRoot
    $env:APPDATA = $appRoot
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $script -NonInteractive -InstallDir $install
    Assert ($LASTEXITCODE -eq 0) 'installer returned a failure code'
    $config = Join-Path $profileRoot '.pi\agent\mcp.json'
    Assert (Test-Path -LiteralPath $config -PathType Leaf) 'isolated PI config was not created'
    $json = Get-Content -Raw -LiteralPath $config | ConvertFrom-Json
    Assert ($null -ne $json.mcpServers.savemyliver) 'SaveMyLiver MCP entry is missing'
    Assert (Test-Path -LiteralPath (Join-Path $install 'savemyliver.exe') -PathType Leaf) 'installed executable is missing'
    New-Item -ItemType Directory -Force -Path (Join-Path $install 'local') | Out-Null
    'preserve-me' | Set-Content -Encoding utf8 -LiteralPath (Join-Path $install 'local\acceptance-note.txt')
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $install 'uninstall.ps1') -Mode Uninstall -NonInteractive -InstallDir $install
    Assert ($LASTEXITCODE -eq 0) 'uninstaller returned a failure code'
    Assert (Test-Path -LiteralPath (Join-Path $install 'local\acceptance-note.txt') -PathType Leaf) 'uninstall removed user data'
    Assert (-not (Test-Path -LiteralPath (Join-Path $install 'savemyliver.exe') -PathType Leaf)) 'uninstall left managed executable'
    Write-Output 'installer isolated acceptance OK'
} finally {
    if (Test-Path -LiteralPath $root) { Remove-Item -Recurse -Force -LiteralPath $root }
}
