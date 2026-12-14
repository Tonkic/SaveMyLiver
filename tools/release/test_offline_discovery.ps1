# PS 5.1 / 7 offline regression. The release script below is a harmless local fixture.
[CmdletBinding()]
param()
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression
$bootstrap = Join-Path $PSScriptRoot '../Install-SaveMyLiver-FromManifest.ps1'
$work = Join-Path ([IO.Path]::GetTempPath()) ('sml-discovery-' + [guid]::NewGuid().ToString('N'))
$inner = Join-Path $work 'release pair'
$downloads = Join-Path $work ([string][char]0x4e2d + [char]0x6587 + ' downloads')
$out = Join-Path $work 'verified'
$pin = Join-Path $work 'release.json'
$tag = 'v0.1.0-preview.1'
$scriptFile = Join-Path $inner 'Install-SaveMyLiver.ps1'
$innerZip = Join-Path $inner 'SaveMyLiver-test-windows-x64.zip'
$outer = Join-Path $downloads 'SaveMyLiver-offline-test.zip'
$oldMarker = $env:SML_DISCOVERY_TEST
$env:SML_DISCOVERY_TEST = Join-Path $work 'fixture-executed'
function Describe-SmlTestFile([string]$File) {
    return @{
        filename = [IO.Path]::GetFileName($File)
        size = (Get-Item -LiteralPath $File).Length
        sha256 = (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant()
    }
}
function Write-SmlTestManifest {
    @{schema_version = 1; releases = @($row)} | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $pin -Encoding UTF8
}
function New-SmlTestZip([string]$File, [string]$Variant) {
    $names = @('Install-SaveMyLiver.ps1', $row.bundle.filename, 'SHA256SUMS.txt', 'INSTALL.zh-CN.txt')
    if ($Variant -eq 'traversal') { $names[3] = '../outside.txt' }
    if ($Variant -eq 'case') { $names[3] = 'install.zh-CN.txt' }
    if ($Variant -eq 'duplicate') { $names[3] = $names[2] }
    if ($Variant -eq 'extra') { $names += 'unexpected.exe' }
    $raw = [IO.File]::Open($File, [IO.FileMode]::Create)
    try {
        $zip = [IO.Compression.ZipArchive]::new($raw, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($name in $names) {
                $entry = $zip.CreateEntry($name)
                if ($Variant -eq 'link' -and $name -eq 'SHA256SUMS.txt') {
                    $entry.ExternalAttributes = 0xA0000000
                }
                $stream = $entry.Open()
                try {
                    [byte[]]$bytes = @(65,66,67)
                    if ($name -ceq $names[0]) { $bytes = [IO.File]::ReadAllBytes($scriptFile) }
                    if ($name -ceq $names[1]) { $bytes = [IO.File]::ReadAllBytes($innerZip) }
                    if ($name -ceq $names[2] -and $Variant -eq 'large') { $bytes = [byte[]]::new(1MB + 1) }
                    if (($name -ceq $names[0] -and $Variant -eq 'script') -or
                        ($name -ceq $names[1] -and $Variant -eq 'bundle')) {
                        $bytes[$bytes.Length - 1] = $bytes[$bytes.Length - 1] -bxor 1
                    }
                    $stream.Write($bytes, 0, $bytes.Length)
                } finally { $stream.Dispose() }
            }
        } finally { $zip.Dispose() }
    } finally { $raw.Dispose() }
}
function Require-SmlRefusal([scriptblock]$Action, [string]$Label) {
    $blocked = $false
    try { $null = & $Action }
    catch { $blocked = $true }
    if (-not $blocked -or (Test-Path -LiteralPath $env:SML_DISCOVERY_TEST)) {
        throw "Verification failed to stop before execution: $Label"
    }
}
try {
    $null = [IO.Directory]::CreateDirectory($inner)
    $null = [IO.Directory]::CreateDirectory($downloads)
    @'
param([string]$ZipPath, [string]$Sha256, [switch]$ConfigurePi, [switch]$LaunchHud, [string]$PiAgentDir)
[IO.File]::WriteAllText($env:SML_DISCOVERY_TEST, 'ran')
@{sha256=$Sha256; pi=[bool]$ConfigurePi; hud=[bool]$LaunchHud; profile=$PiAgentDir} | ConvertTo-Json -Compress
'@ | Set-Content -LiteralPath $scriptFile -Encoding ascii
    [IO.File]::WriteAllBytes($innerZip, [byte[]](80,75,3,4))
    $row = @{
        version = $tag; channel = 'preview'; commit = 'a' * 40
        installer = Describe-SmlTestFile $scriptFile
        bundle = Describe-SmlTestFile $innerZip
        sources = @{gitee = $null; github = $null; lanzou = $null}
    }
    New-SmlTestZip $outer 'good'
    $row.offline_package = Describe-SmlTestFile $outer
    Write-SmlTestManifest

    $null = . $bootstrap -ManifestPath $pin -Version $tag -Source offline -Directory $inner -StageOnly
    $test = @{calls = 0; mode = 'ok'; cache = ''; last = ''}
    function Receive-SmlAsset(
        [uri]$Uri, [string]$Source, [string]$Version, [object]$Asset, [string]$Destination, [string]$CacheDirectory
    ) {
        $test.calls++
        $test.last = $Source
        $test.cache = $CacheDirectory
        if ($Source -eq 'github') { throw 'Unexpected GitHub request.' }
        if ($test.mode -eq 'unavailable') {
            $err = [InvalidOperationException]::new('simulated availability failure')
            $err.Data['SmlDownloadKind'] = 'Availability'
            throw $err
        }
        if ($test.mode -eq 'trust') { throw 'simulated trust refusal' }
        if ($test.mode -eq 'corrupt') { [IO.File]::WriteAllBytes($Destination, [byte[]](1,2)); return }
        if ($Uri.Host -ne 'gitee.com' -or $Asset.filename -cne $row.offline_package.filename) {
            throw 'Expected the single verified Gitee download, not another source.'
        }
        [IO.File]::Copy($outer, $Destination)
    }
    $params = @{ManifestPath = $pin; Version = $tag; Directory = $out}
    $staged = Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads -StageOnly | ConvertFrom-Json
    if ($staged.source -ne 'offline' -or $test.calls -ne 0 -or
        (Test-Path -LiteralPath $env:SML_DISCOVERY_TEST) -or
        (Get-FileHash -LiteralPath $staged.bundle_path).Hash -ine $row.bundle.sha256 -or
        (Get-FileHash -LiteralPath $staged.installer_path).Hash -ine $row.installer.sha256) {
        throw 'StageOnly must return the verified inner pair without executing anything.'
    }
    $pair = Split-Path -Parent $staged.installer_path
    $null = Invoke-SaveMyLiverManifestBootstrap -ManifestPath $pin -Version $tag -Source offline -Directory $pair -StageOnly
    if (@(Get-ChildItem -LiteralPath $pair).Count -ne 2) { throw 'Unexpected extracted sidecar.' }

    $renamed = Join-Path $downloads 'renamed (1).zip'
    Move-Item -LiteralPath $outer -Destination $renamed
    Require-SmlRefusal { Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads } 'renamed candidate not auto-selected'
    $handoff = Invoke-SaveMyLiverManifestBootstrap @params -OfflinePackage $renamed -ConfigurePi -LaunchHud -PiAgentDir 'PROFILE' | ConvertFrom-Json
    if (-not $handoff.pi -or -not $handoff.hud -or $handoff.profile -cne 'PROFILE' -or
        $handoff.sha256 -cne $row.bundle.sha256 -or $test.calls -ne 0) {
        throw 'Explicit renamed local ZIP was not handed off safely.'
    }
    Remove-Item -LiteralPath $env:SML_DISCOVERY_TEST
    foreach ($goodPage in @('https://sml.lanzoui.com/share1', 'https://savemyliver.lanzoul.com/share1')) {
        $row.sources.lanzou = @{page = $goodPage}
        Write-SmlTestManifest
        $manual = Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads | ConvertFrom-Json
        if ($manual.status -cne 'manual_download_required' -or $manual.page -cne $goodPage -or
            $manual.filename -cne $row.offline_package.filename -or $manual.sha256 -cne $row.offline_package.sha256 -or
            $manual.size -ne $row.offline_package.size -or $test.calls -ne 0 -or
            (Test-Path -LiteralPath $env:SML_DISCOVERY_TEST)) {
            throw 'Browser handoff did not display the exact offline file without starting a download or install.'
        }
    }
    Require-SmlRefusal { Invoke-SaveMyLiverManifestBootstrap @params -Source offline -DownloadDirectory $downloads } 'offline mode does not suggest network actions'
    foreach ($badPage in @('http://sml.lanzoui.com/share1', 'https://lanzoui.com.example.org/share1',
        'https://lanzou.com:443/share1','https://sml.lanzoui.com/share1?token=unsafe',
        'https://user@lanzou.com/share1','https://lanzoux.com/share1#code', 'https://127.0.0.1/share1',
        'http://savemyliver.lanzoul.com/share1', 'https://lanzoul.com/share1', 'https://other.lanzoul.com/share1',
        'https://not-savemyliver.lanzoul.com/share1', 'https://sub.savemyliver.lanzoul.com/share1',
        'https://savemyliver.lanzoul.com.example.org/share1', 'https://savemyliver.lanzoul.com./share1',
        'https://savemyliver.lanzoul.com:443/share1', 'https://savemyliver.lanzoul.com:8443/share1',
        'https://savemyliver.lanzoul.com/share1?token=unsafe', 'https://savemyliver.lanzoul.com/share1#code',
        'https://user@savemyliver.lanzoul.com/share1')) {
        $row.sources.lanzou.page = $badPage
        Write-SmlTestManifest
        Require-SmlRefusal { Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads } 'invalid share URL'
        if ($test.calls -ne 0) { throw 'An invalid share URL triggered a download.' }
    }

    $row.sources.lanzou.page = 'https://savemyliver.lanzoul.com/share1'
    $row.sources.gitee = @{offline = "https://gitee.com/savemyliver/SaveMyLiver/releases/download/$tag/$($row.offline_package.filename)"}
    Write-SmlTestManifest
    $test.mode = 'unavailable'
    $manual = Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads | ConvertFrom-Json
    if ($manual.status -ne 'manual_download_required' -or $test.calls -ne 1) { throw 'Offline handoff after availability failure expected.' }
    Move-Item -LiteralPath $renamed -Destination $outer
    $recovered = Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads -StageOnly | ConvertFrom-Json
    if ($recovered.source -ne 'offline' -or $test.calls -ne 2) { throw 'Local fallback expected.' }
    foreach ($mode in @('corrupt','trust')) {
        $test.mode = $mode
        Require-SmlRefusal { Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads } 'never fall back after integrity or trust failure'
    }
    $test.mode = 'ok'
    $cache = Join-Path $work 'private cache'
    $remote = Invoke-SaveMyLiverManifestBootstrap @params -CacheDirectory $cache -DownloadDirectory $downloads -StageOnly | ConvertFrom-Json
    if ($test.last -ne 'gitee' -or $remote.source -ne 'gitee' -or $test.cache -ne $cache) { throw 'Expected verified Gitee first.' }
    $row.sources.gitee.offline = "https://github.com/Tonkic/SaveMyLiver/releases/download/$tag/$($row.offline_package.filename)"
    Write-SmlTestManifest
    $count = $test.calls
    Require-SmlRefusal { Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads } 'untrusted Gitee origin'
    if ($test.calls -ne $count) { throw 'Refused origin was contacted.' }

    $row.sources.gitee = $null
    $tampered = [IO.File]::ReadAllBytes($outer)
    $tampered[0] = $tampered[0] -bxor 1
    [IO.File]::WriteAllBytes($outer, $tampered)
    Write-SmlTestManifest
    Require-SmlRefusal { Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads } 'outer SHA mismatch'
    foreach ($variant in @('case','traversal','extra','link','large','duplicate','script','bundle')) {
        New-SmlTestZip $outer $variant
        # Re-pin only the outer bytes to exercise independent inner checks.
        $row.offline_package = Describe-SmlTestFile $outer
        Write-SmlTestManifest
        Require-SmlRefusal { Invoke-SaveMyLiverManifestBootstrap @params -DownloadDirectory $downloads } $variant
    }
    if (-not (Test-Path -LiteralPath $outer)) { throw 'Original offline file was deleted.' }
    Write-Host 'Domestic, browser handoff, exact local discovery, integrity and safe import passed.'
} finally {
    [Environment]::SetEnvironmentVariable('SML_DISCOVERY_TEST', $oldMarker, 'Process')
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
