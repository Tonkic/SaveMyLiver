# Offline PowerShell 5.1/7 regression. Never elevate, access the network or touch installed products.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$bootstrap = Join-Path $PSScriptRoot '../Install-SaveMyLiver-FromManifest.ps1'
$work = Join-Path ([IO.Path]::GetTempPath()) ('sml-y-test-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory $work
function ExpectFailure([scriptblock]$Action, [string]$Pattern) {
    try { & $Action } catch { if ($_.Exception.Message -notmatch $Pattern) { throw }; return }
    throw "Expected refusal: $Pattern"
}
try {
    $missing = Join-Path $work 'missing.json'
    ExpectFailure { & $bootstrap -ManifestPath $missing -Version v1 -WithYomori -StageOnly } 'StageOnly'
    ExpectFailure { & $bootstrap -ManifestPath $missing -Version v1 -AllowYomoriGitHub } 'WithYomori'
    ExpectFailure { & $bootstrap -ManifestPath $missing -Version v1 -AllowYomoriGitee } 'WithYomori'
    # Load the same helpers as the public entry point using an inert local release pair.
    $asset = Join-Path $work 'Yomori-2.6.4-setup.exe'
    $scriptFile = Join-Path $work 'Install-SaveMyLiver.ps1'
    $bundle = Join-Path $work 'SaveMyLiver-test-windows-x64.zip'
    foreach ($file in $scriptFile,$bundle,$asset) { [IO.File]::WriteAllBytes($file,[byte[]](1,2,3)) }
    function Describe([string]$File) {
        @{filename=[IO.Path]::GetFileName($File);size=3;sha256=(Get-FileHash $File).Hash}
    }
    $row = @{version='v1';channel='stable';commit='a'*40;installer=Describe $scriptFile;bundle=Describe $bundle}
    $manifest = Join-Path $work 'manifest.json'
    @{schema_version=1; releases=@($row)} | ConvertTo-Json -Depth 8 | Set-Content -Encoding UTF8 $manifest
    . $bootstrap -ManifestPath $manifest -Version v1 -Source offline -Directory $work -StageOnly | Out-Null
    $pin = Get-SmlYomoriAsset $false $false 'Yomori-2.6.4-setup.exe'
    Assert-SmlAssetUri $pin.url yomori-github v2.6.4 $pin.filename
    Assert-SmlAssetUri 'https://release-assets.githubusercontent.com/github-production-release-asset/1479570241/ab-cd' yomori-github v2.6.4 $pin.filename -Redirect
    foreach ($url in $pin.url.Replace('https:', 'http:'),
        'https://release-assets.githubusercontent.com/github-production-release-asset/999/ab-cd',
        'https://github.com/AITNR/Yomori/releases/latest/download/setup.exe') {
        ExpectFailure { Assert-SmlAssetUri $url yomori-github v2.6.4 $pin.filename -Redirect } 'official|HTTPS'
    }
    $mock = @{state='installed';probe=@{status='not_ready'};started=0;downloads=0;metadata=0;github=0}
    $fixture=Describe $asset
    $future='v87.12.3'
    $name='Yomori-87.12.3-setup.exe'
    $data=[pscustomobject]@{name=$name;size=3;digest=('sha256:'+$fixture.sha256.ToLowerInvariant());state='uploaded';
        browser_download_url="https://github.com/AITNR/Yomori/releases/download/$future/$name"}
    $release=[pscustomobject]@{tag_name=$future;draft=$false;prerelease=$false;published_at='now';assets=@($data)}
    $mock.location="https://gitee.com/AITNR/Yomori/releases/tag/$future"
    $mock.release=$release
    function Get-SmlYomoriMetadata($Provider,$Tag) {
        $mock.metadata++
        if ($Provider -eq 'gitee') { return $mock.location }
        if ($Tag -and $Tag -cne $future) { throw 'Wrong tag queried' }
        $mock.github++
        return $mock.release
    }
    ExpectFailure { Get-SmlYomoriAsset $true $false '' } 'AllowYomoriGitHub'
    if ($mock.github) { throw 'Implicit GitHub call' }
    $nextAsset=Get-SmlYomoriAsset $true $true ''
    if ($nextAsset.version -cne $future -or $nextAsset.url -cne "https://gitee.com/AITNR/Yomori/releases/download/$future/$name") { throw 'Pinned or wrong version' }
    Assert-SmlAssetUri $nextAsset.url yomori-gitee $future $name
    Assert-SmlAssetUri "https://gitee.com/AITNR/Yomori/attach_files/18/download/$name" yomori-gitee $future $name -Redirect
    $cdn="https://foruda.gitee.com/attach_file/18/$($name.ToLowerInvariant())?signed=1"
    Assert-SmlAssetUri $cdn yomori-gitee $future $name -Redirect
    foreach ($bad in $cdn,$nextAsset.url.Replace('AITNR','Other'),$nextAsset.url.Replace($future,'v1.0.0'),$data.browser_download_url) {
        ExpectFailure { Assert-SmlAssetUri $bad yomori-gitee $future $name } 'official'
    }
    foreach ($bad in 'test-build','v2.7.0-dev.1','v3.0.0?x=1','v2.7.0-rc1') {
        $mock.location="https://gitee.com/AITNR/Yomori/releases/tag/$bad"
        ExpectFailure { Get-SmlYomoriAsset $true $true '' } 'redirect'
    }
    $mock.location="/AITNR/Yomori/releases/tag/$future"
    $release.prerelease=$true
    ExpectFailure { Get-SmlYomoriAsset $true $true '' } 'not stable'
    $release.prerelease=$false
    $release.assets=@($data,$data)
    ExpectFailure { Get-SmlYomoriAsset $true $true '' } 'ambiguous'
    $release.assets=@($data)
    $data.digest='sha256:bad'
    ExpectFailure { Get-SmlYomoriAsset $true $true '' } 'SHA-256'
    $data.digest='sha256:'+$fixture.sha256.ToLowerInvariant()
    $mock.metadata=0
    function Get-SmlYomoriInstallState { $mock.state }
    function Get-SmlYomoriProbe { $mock.probe }
    function Start-SmlYomoriWizard([string]$Setup) {
        if ($Setup -eq $asset -or (Get-FileHash $Setup).Hash -ne $fixture.sha256) { throw 'Invalid staged file' }
        $mock.started++; $mock.state='installed'
    }
    function Receive-SmlAsset($Uri,$Source,$Version,$Asset,$Destination,$Cache) {
        if ($Version -cne $future -or $Source -ne 'yomori-gitee' -or $Uri -cne $nextAsset.url) { throw 'Unexpected download' }
        $mock.downloads++; [IO.File]::WriteAllBytes($Destination,[byte[]](1,2,3))
    }
    if ((Invoke-SmlYomoriSetup x '' $true '' $true).status -ne 'start_or_enable_mcp' -or $mock.metadata) { throw 'Reinstall risk' }
    $mock.state='incomplete'
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'installation_unconfirmed') { throw 'Broken registration' }
    $mock.state='absent'
    ExpectFailure { Invoke-SmlYomoriSetup x $asset $true '' } 'size or SHA-256'
    ExpectFailure { Invoke-SmlYomoriSetup x $missing $true '' } 'not found'
    if ($mock.metadata) { throw 'Unexpected metadata request' }
    $null=Invoke-SmlYomoriSetup x '' $true '' $true
    $mock.state='absent'
    $localFixture=Join-Path $work $name
    [IO.File]::Copy($asset,$localFixture)
    if ((Invoke-SmlYomoriSetup x $localFixture $true '').action -ne 'wizard_completed') { throw 'Local handoff' }
    $mock.state='absent'
    function Get-SmlYomoriAsset { return $null }
    if ((Invoke-SmlYomoriSetup x '' $false '').status -ne 'installer_required') { throw 'Implicit network' }
    $mock.probe=@{status='connected';control_allowed=$false;activity_input_tools_ready=$true;online=0}
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'authorization_required') { throw 'Missing consent' }
    $mock.probe.control_allowed=$true
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'channel_required') { throw 'Missing channel' }
    $mock.probe.online=1
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'online_channel_detected') { throw 'Online' }
    if ($mock.started -ne 2 -or $mock.downloads -ne 1) { throw 'Unexpected execution or network access' }
    Write-Host 'Yomori offline bootstrap checks passed.'
} finally { Remove-Item -LiteralPath $work -Recurse -Force }
