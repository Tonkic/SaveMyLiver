# SaveMyLiver user-level Windows installer/uninstaller.
# No elevation, credentials, game-window registration, or Yomori download.
[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet('Install','Uninstall')]
    [string]$Mode = 'Install',
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'SaveMyLiver'),
    [switch]$NonInteractive,
    [switch]$InstallYomori,
    [string]$YomoriPackage,
    [string]$YomoriVersion,
    [string]$YomoriSource,
    [string]$YomoriSha256
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Fail([string]$Message) { throw "SaveMyLiver installer: $Message" }
function Read-JsonFile([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { Fail "missing manifest: $Path" }
    return (Get-Content -Raw -LiteralPath $Path | ConvertFrom-Json)
}
function Sha256([string]$Path) { return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant() }
function Confirm-InstallYomori {
    if ($InstallYomori) { return $true }
    if ($NonInteractive) { return $false }
    $answer = Read-Host '同时安装 Yomori？默认是 (Y/n)'
    return [string]::IsNullOrWhiteSpace($answer) -or $answer.Trim().ToLowerInvariant() -in @('y','yes','是')
}
function Copy-SafeFile([string]$Source, [string]$Destination) {
    $parent = Split-Path -Parent $Destination
    New-Item -ItemType Directory -Force -Path $parent | Out-Null
    Copy-Item -LiteralPath $Source -Destination $Destination -Force
}
function Copy-Payload([string]$Root, [string]$Destination, [object]$Manifest) {
    foreach ($relative in @($Manifest.managedFiles)) {
        $source = Join-Path $Root $relative
        if (-not (Test-Path -LiteralPath $source -PathType Leaf)) { Fail "payload is missing managed file: $relative" }
        Copy-SafeFile $source (Join-Path $Destination $relative)
    }
    foreach ($relative in @($Manifest.defaultFiles)) {
        $source = Join-Path $Root $relative
        $target = Join-Path $Destination $relative
        if ((Test-Path -LiteralPath $source -PathType Leaf) -and -not (Test-Path -LiteralPath $target)) {
            Copy-SafeFile $source $target
        }
    }
}
function Remove-ManagedFiles([string]$Destination, [object]$Manifest) {
    foreach ($relative in @($Manifest.managedFiles)) {
        $path = Join-Path $Destination $relative
        if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path -Force }
    }
    $uninstaller = Join-Path $Destination 'uninstall.ps1'
    if (Test-Path -LiteralPath $uninstaller -PathType Leaf) { Remove-Item -LiteralPath $uninstaller -Force }
    $cmd = Join-Path $Destination 'Uninstall-SaveMyLiver.cmd'
    if (Test-Path -LiteralPath $cmd -PathType Leaf) { Remove-Item -LiteralPath $cmd -Force }
}
function Install-StartMenuLink([string]$Target) {
    $menu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SaveMyLiver'
    New-Item -ItemType Directory -Force -Path $menu | Out-Null
    $cmd = Join-Path $menu 'SaveMyLiver.cmd'
    $content = "@echo off`r`n" + 'start "" "' + $Target + '" gui' + "`r`n"
    $content | Set-Content -Encoding ascii -LiteralPath $cmd
    $uninstall = Join-Path $menu 'Uninstall SaveMyLiver.cmd'
    $uninstallTarget = Join-Path (Split-Path $Target) 'uninstall.ps1'
    $content = "@echo off`r`n" + 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "' + $uninstallTarget + '" -Mode Uninstall' + "`r`n"
    $content | Set-Content -Encoding ascii -LiteralPath $uninstall
}
function Install-YomoriPackage([string]$Destination) {
    if ([string]::IsNullOrWhiteSpace($YomoriPackage)) {
        Write-Host 'Yomori: 未提供经过固定版本和 SHA-256 校验的安装包，已跳过。可稍后从受信来源导入。' -ForegroundColor Yellow
        return $false
    }
    if (-not (Test-Path -LiteralPath $YomoriPackage -PathType Leaf)) { Fail "Yomori package not found: $YomoriPackage" }
    if ([string]::IsNullOrWhiteSpace($YomoriVersion) -or [string]::IsNullOrWhiteSpace($YomoriSource) -or [string]::IsNullOrWhiteSpace($YomoriSha256)) {
        Fail 'Yomori requires version, source and SHA-256; refusing an unverified package'
    }
    $actual = Sha256 $YomoriPackage
    if ($actual -ne $YomoriSha256.ToLowerInvariant()) { Fail "Yomori SHA-256 mismatch: expected $YomoriSha256, got $actual" }
    $target = Join-Path $env:LOCALAPPDATA 'Yomori'
    $temp = Join-Path ([IO.Path]::GetTempPath()) ('yomori-install-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $temp | Out-Null
    try {
        Expand-Archive -LiteralPath $YomoriPackage -DestinationPath $temp -Force
        $marker = [ordered]@{ version=$YomoriVersion; source=$YomoriSource; sha256=$actual; installedAt=(Get-Date).ToUniversalTime().ToString('o') } | ConvertTo-Json
        New-Item -ItemType Directory -Force -Path $target | Out-Null
        Get-ChildItem -LiteralPath $temp -Force | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $target -Recurse -Force }
        $marker | Set-Content -Encoding utf8 -LiteralPath (Join-Path $target 'savemyliver-install-source.json')
        Write-Host "Yomori $YomoriVersion installed/reused at $target (SHA-256 $actual)."
        return $true
    } finally { if (Test-Path -LiteralPath $temp) { Remove-Item -Recurse -Force -LiteralPath $temp } }
}

if ($Mode -eq 'Uninstall') {
    $manifestPath = Join-Path $InstallDir 'installer-manifest.json'
    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) { Write-Host "SaveMyLiver is not installed at $InstallDir"; exit 0 }
    $manifest = Read-JsonFile $manifestPath
    if (-not $NonInteractive) {
        $answer = Read-Host "删除 SaveMyLiver 程序文件，但保留用户数据、活动包、日志和 PI 配置？(y/N)"
        if ($answer.Trim().ToLowerInvariant() -notin @('y','yes','是')) { Write-Host 'Uninstall cancelled.'; exit 0 }
    }
    Remove-ManagedFiles $InstallDir $manifest
    Remove-Item -LiteralPath $manifestPath -Force -ErrorAction SilentlyContinue
    $menu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SaveMyLiver'
    if (Test-Path -LiteralPath $menu) { Remove-Item -Recurse -Force -LiteralPath $menu }
    Write-Host "SaveMyLiver program files removed. User data was preserved at $InstallDir."
    exit 0
}

$packageRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not (Test-Path -LiteralPath (Join-Path $packageRoot 'installer-manifest.json') -PathType Leaf)) {
    $packageRoot = Split-Path -Parent $packageRoot
}
$manifest = Read-JsonFile (Join-Path $packageRoot 'installer-manifest.json')
$portable = Join-Path $packageRoot $manifest.portable
if (-not (Test-Path -LiteralPath $portable -PathType Leaf)) { Fail "missing portable payload: $portable" }
$portableHash = Sha256 $portable
if ($portableHash -ne $manifest.portableSha256) { Fail "portable payload SHA-256 mismatch" }
$installYomori = Confirm-InstallYomori
if ($installYomori) {
    Write-Host "Yomori option: default enabled. Source/version/hash must be supplied; no unknown download will occur."
    if ($manifest.yomori.available -ne $true -and [string]::IsNullOrWhiteSpace($YomoriPackage)) {
        Write-Host 'No verified Yomori attachment is bundled in this release; continuing without Yomori.' -ForegroundColor Yellow
        $installYomori = $false
    }
}

$temp = Join-Path ([IO.Path]::GetTempPath()) ('savemyliver-install-' + [guid]::NewGuid().ToString('N'))
$backup = Join-Path $temp 'backup'
$extract = Join-Path $temp 'payload'
    $piBackup = $null
try {
    New-Item -ItemType Directory -Force -Path $extract,$backup | Out-Null
    Expand-Archive -LiteralPath $portable -DestinationPath $extract -Force
    $payloadRoot = Join-Path $extract 'SaveMyLiver'
    if (-not (Test-Path -LiteralPath $payloadRoot -PathType Container)) { $payloadRoot = $extract }
    $oldManifestPath = Join-Path $InstallDir 'installer-manifest.json'
    if (Test-Path -LiteralPath $oldManifestPath -PathType Leaf) {
        $oldManifest = Read-JsonFile $oldManifestPath
        foreach ($relative in @($oldManifest.managedFiles)) {
            $old = Join-Path $InstallDir $relative
            if (Test-Path -LiteralPath $old -PathType Leaf) { Copy-SafeFile $old (Join-Path $backup $relative) }
        }
    }
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Payload $payloadRoot $InstallDir $manifest
    $manifestJson = $manifest | ConvertTo-Json -Depth 10
    $manifestJson | Set-Content -Encoding utf8 -LiteralPath (Join-Path $InstallDir 'installer-manifest.json')
    Copy-SafeFile $MyInvocation.MyCommand.Path (Join-Path $InstallDir 'uninstall.ps1')
    Copy-SafeFile (Join-Path $packageRoot 'Uninstall-SaveMyLiver.cmd') (Join-Path $InstallDir 'Uninstall-SaveMyLiver.cmd')
    Install-StartMenuLink (Join-Path $InstallDir 'savemyliver.exe')
    Push-Location $InstallDir
    try {
        $piOutput = & (Join-Path $InstallDir 'savemyliver.exe') install
        $piOutput | Out-Host
        if ($LASTEXITCODE) { Fail 'PI registration failed; installation was not completed' }
        $piResult = $piOutput | Select-Object -Last 1 | ConvertFrom-Json
        $piBackup = if ($null -ne $piResult.backup) { [string]$piResult.backup } else { $null }
    } finally { Pop-Location }
    if ($installYomori -and -not [string]::IsNullOrWhiteSpace($YomoriPackage)) { [void](Install-YomoriPackage $InstallDir) }
    Write-Host "SaveMyLiver installed to $InstallDir. Restart PI to load the MCP service."
} catch {
    Write-Error $_
    foreach ($relative in @($manifest.managedFiles)) {
        $target = Join-Path $InstallDir $relative
        $saved = Join-Path $backup $relative
        if (Test-Path -LiteralPath $saved -PathType Leaf) { Copy-SafeFile $saved $target }
        elseif (Test-Path -LiteralPath $target -PathType Leaf) { Remove-Item -LiteralPath $target -Force }
    }
    if ($null -ne $piBackup -and (Test-Path -LiteralPath $piBackup -PathType Leaf)) {
        Copy-SafeFile $piBackup (Join-Path (Split-Path -Parent $piBackup) 'mcp.json')
    }
    throw
} finally {
    if (Test-Path -LiteralPath $temp) { Remove-Item -Recurse -Force -LiteralPath $temp }
}
