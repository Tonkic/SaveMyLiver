# Run with PowerShell 5.1 or 7. All fixtures are local; no GitHub requests are allowed.
[CmdletBinding()]
param(
    [string]$ManifestPath,
    [string]$ReleaseDirectory,
    [string]$Version = 'v0.1.0-preview.1',
    [switch]$RunRealInstall
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$publishedManifestPath = $ManifestPath
$publishedReleaseDirectory = $ReleaseDirectory
$bootstrap = Join-Path $PSScriptRoot '../Install-SaveMyLiver-FromManifest.ps1'
$work = Join-Path ([IO.Path]::GetTempPath()) "sml-first-install-$([guid]::NewGuid())"
$unicode = [string][char]0x4e2d + [char]0x6587
$fixture = Join-Path $work ($unicode + ' empty directory')
$null = New-Item -ItemType Directory -Path $fixture -Force
$devNullProxy = 'http://127.0.0.1:1'
$old = @{}
foreach ($name in @('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','NO_PROXY','LOCALAPPDATA')) {
    $old[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
function MustFail([scriptblock]$Action, [string]$Reason) {
    $succeeded = $false
    try { $null = & $Action; $succeeded = $true }
    catch { Write-Host "Expected refusal: $Reason" }
    if ($succeeded) { throw "Unexpected success: $Reason" }
}
function DescribeFile([string]$file) {
    @{
        filename = [IO.Path]::GetFileName($file)
        size = (Get-Item -LiteralPath $file).Length
        sha256 = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    }
}
try {
    foreach ($name in @('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY')) {
        [Environment]::SetEnvironmentVariable($name, $devNullProxy, 'Process')
    }
    [Environment]::SetEnvironmentVariable('NO_PROXY', '', 'Process')
    $manifest = Join-Path $work 'windows-x64.json'
    $installer = Join-Path $fixture 'Install-SaveMyLiver.ps1'
    $bundle = Join-Path $fixture 'SaveMyLiver-0.1.0-aaaaaaaaaaaa-windows-x64.zip'
    Set-Content -LiteralPath $installer -Value 'throw "StageOnly must not execute the installer"' -Encoding ascii
    [IO.File]::WriteAllBytes($bundle, [byte[]](80,75,3,4))
    $fixtureRow = @{
        version = $Version; channel = 'preview'; commit = 'a' * 40
        installer = DescribeFile $installer; bundle = DescribeFile $bundle
        sources = @{
            github = @{
                installer = "https://github.com/Tonkic/SaveMyLiver/releases/download/$Version/Install-SaveMyLiver.ps1"
                bundle = "https://github.com/Tonkic/SaveMyLiver/releases/download/$Version/$([IO.Path]::GetFileName($bundle))"
            }
            gitee = $null; lanzou = $null
        }
    }
    @{schema_version=1; releases=@($fixtureRow)} | ConvertTo-Json -Depth 9 |
        Set-Content -LiteralPath $manifest -Encoding UTF8
    $result = . $bootstrap -ManifestPath $manifest -Version $Version -Source offline -Directory $fixture -StageOnly |
        ConvertFrom-Json
    if ($result.source -ne 'offline' -or $result.version -ne $Version) {
        throw 'Offline staging did not prove exact preview version.'
    }
    MustFail { & $bootstrap -ManifestPath $manifest -Version $Version -Directory $fixture -StageOnly } 'Default Gitee cannot fall back to GitHub'
    MustFail { & $bootstrap -ManifestPath $manifest -Version v9.0.0-preview.9 -Source offline -Directory $fixture -StageOnly } 'Unknown preview version'
    $rawInstaller = [IO.File]::ReadAllBytes($installer)
    try {
        $bad = [byte[]]$rawInstaller.Clone()
        $bad[0] = $bad[0] -bxor 1
        [IO.File]::WriteAllBytes($installer, $bad)
        MustFail { & $bootstrap -ManifestPath $manifest -Version $Version -Source offline -Directory $fixture -StageOnly } 'Installer digest mismatch'
    }
    finally { [IO.File]::WriteAllBytes($installer, $rawInstaller) }
    [IO.File]::WriteAllBytes($bundle, [byte[]](80,75,3,5))
    MustFail { & $bootstrap -ManifestPath $manifest -Version $Version -Source offline -Directory $fixture -StageOnly } 'ZIP digest mismatch'

    # Replace only the HTTP transport in this test scope. Production URI/redirect,
    # size, hash and staging guards stay active. GitHub and all other hosts are unreachable.
    $state = @{ calls = [Collections.Generic.List[string]]::new(); attack = $false }
    $giteeOut = Join-Path $work ($unicode + ' Gitee empty directory')
    $fixtureRow.sources.gitee = @{
        installer = 'https://gitee.com/savemyliver/SaveMyLiver/attach_files/123/download/Install-SaveMyLiver.ps1'
        bundle = "https://gitee.com/savemyliver/SaveMyLiver/releases/download/$Version/$($fixtureRow.bundle.filename)"
    }
    @{schema_version=1; releases=@($fixtureRow)} | ConvertTo-Json -Depth 9 |
        Set-Content -LiteralPath $manifest -Encoding UTF8
    function Send-SmlAssetRequest([object]$Client, [uri]$Uri, [Threading.CancellationToken]$Token) {
        $state.calls.Add($Uri.Host)
        if ($Uri.Host -notin @('gitee.com','foruda.gitee.com')) {
            throw 'GitHub and all other hosts are blocked in the transport fixture.'
        }
        if ($Uri.Host -eq 'gitee.com' -and $Uri.AbsolutePath.EndsWith('.ps1')) {
            $response = [Net.Http.HttpResponseMessage]::new([Net.HttpStatusCode]::Found)
            $destination = if ($state.attack) {
                'https://github.com/Tonkic/SaveMyLiver/releases/download/v0.1.0-preview.1/Install-SaveMyLiver.ps1'
            } else {
                'https://foruda.gitee.com/attach_file/123/Install-SaveMyLiver.ps1?token=test&ts=123&attname=Install-SaveMyLiver.ps1'
            }
            $response.Headers.Location = [uri]$destination
            return $response
        }
        $response = [Net.Http.HttpResponseMessage]::new([Net.HttpStatusCode]::OK)
        $payload = if ($Uri.AbsolutePath.EndsWith('.ps1')) { $rawInstaller } else { [byte[]](80,75,3,4) }
        $response.Content = [Net.Http.ByteArrayContent]::new([byte[]]$payload)
        return $response
    }
    $fromGitee = Invoke-SaveMyLiverManifestBootstrap -ManifestPath $manifest -Version $Version `
        -Source gitee -Directory $giteeOut -StageOnly | ConvertFrom-Json
    if ($fromGitee.source -ne 'gitee' -or $state.calls.Count -ne 3 -or
        (($state.calls -join ',') -cne 'gitee.com,foruda.gitee.com,gitee.com')) {
        throw 'Gitee-only staging did not use the expected exclusive sources.'
    }
    $state.calls.Clear()
    $state.attack = $true
    MustFail { Invoke-SaveMyLiverManifestBootstrap -ManifestPath $manifest -Version $Version `
        -Source gitee -Directory $giteeOut -StageOnly } 'Gitee-to-GitHub redirect'
    if ($state.calls.Count -ne 1 -or $state.calls[0] -cne 'gitee.com') {
        throw 'Untrusted redirect was contacted before rejection.'
    }

    # Also exercise the offline install handoff with a fixture script. No online selector
    # may be passed into a release installer after manifest verification.
    [IO.File]::WriteAllBytes($bundle, [byte[]](80,75,3,4))
    @'
param([string]$ZipPath, [string]$Sha256, [switch]$ConfigurePi, [switch]$LaunchHud, [string]$PiAgentDir)
@{ZipPath=$ZipPath; Sha256=$Sha256; ConfigurePi=[bool]$ConfigurePi;
    LaunchHud=[bool]$LaunchHud; PiAgentDir=$PiAgentDir} | ConvertTo-Json -Compress
'@ | Set-Content -LiteralPath $installer -Encoding ascii
    $fixtureRow.installer = DescribeFile $installer
    @{schema_version=1; releases=@($fixtureRow)} | ConvertTo-Json -Depth 9 |
        Set-Content -LiteralPath $manifest -Encoding UTF8
    $state.calls.Clear()
    $piDir = Join-Path $work 'Pi test profile'
    $handoff = Invoke-SaveMyLiverManifestBootstrap -ManifestPath $manifest -Version $Version `
        -Source offline -Directory $fixture -ConfigurePi -LaunchHud -PiAgentDir $piDir | ConvertFrom-Json
    if ($handoff.ZipPath -ne $bundle -or $handoff.Sha256 -ne $fixtureRow.bundle.sha256 -or
        -not $handoff.ConfigurePi -or -not $handoff.LaunchHud -or $handoff.PiAgentDir -ne $piDir -or
        $state.calls.Count -ne 0) { throw 'The local installer handoff was not correctly pinned.' }

    if ($publishedManifestPath -and $publishedReleaseDirectory) {
        $argsForPublished = @{
            ManifestPath=(Resolve-Path -LiteralPath $publishedManifestPath).Path
            Version=$Version; Source='offline'; Directory=(Resolve-Path -LiteralPath $publishedReleaseDirectory).Path
        }
        $state.calls.Clear()
        $verified = Invoke-SaveMyLiverManifestBootstrap @argsForPublished -StageOnly | ConvertFrom-Json
        if ($verified.version -ne $Version -or $verified.source -ne 'offline' -or $state.calls.Count -ne 0) {
            throw 'Local release verification failed or unexpectedly requested the network.'
        }
        Write-Host 'The exact release files matched their manifest offline.'
        if ($RunRealInstall) {
            $env:LOCALAPPDATA = Join-Path $work ($unicode + ' clean profile')
            $null = New-Item -ItemType Directory -Path $env:LOCALAPPDATA
            Invoke-SaveMyLiverManifestBootstrap @argsForPublished
            if ($state.calls.Count -ne 0) { throw 'Offline bootstrap unexpectedly used the network.' }
            $program = Join-Path $env:LOCALAPPDATA 'Programs/SaveMyLiver'
            $current = Get-Content -LiteralPath (Join-Path $program 'current.json') -Raw | ConvertFrom-Json
            $python = Join-Path $program "packages/$($current.package)/runtime/python.exe"
            $demo = & $python -m savemyliver.commands.product demo | ConvertFrom-Json
            if ($LASTEXITCODE -ne 0 -or $demo.status -ne 'succeeded' -or $demo.input_sent) {
                throw 'Offline installed runtime smoke failed.'
            }
            Write-Host 'Local release installer and no-input demo passed; bootstrap made zero HTTP requests.'
        }
    } elseif ($RunRealInstall) { throw 'RunRealInstall requires both real fixture paths.' }
    Write-Host 'First-install manifest/size/SHA/offline checks passed.'
}
finally {
    foreach ($name in $old.Keys) { [Environment]::SetEnvironmentVariable($name, $old[$name], 'Process') }
    Remove-Item -LiteralPath $work -Recurse -Force
}
