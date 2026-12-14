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
    $pin = Get-SmlYomoriAsset
    Assert-SmlAssetUri $pin.url yomori v2.6.4 $pin.filename
    Assert-SmlAssetUri 'https://release-assets.githubusercontent.com/github-production-release-asset/1479570241/ab-cd' yomori v2.6.4 $pin.filename -Redirect
    foreach ($url in 'http://github.com/AITNR/Yomori/releases/download/v2.6.4/Yomori-2.6.4-setup.exe',
        'https://release-assets.githubusercontent.com/github-production-release-asset/999/ab-cd',
        'https://github.com/AITNR/Yomori/releases/latest/download/setup.exe') {
        ExpectFailure { Assert-SmlAssetUri $url yomori v2.6.4 $pin.filename -Redirect } 'official|HTTPS'
    }
    $mock = @{state='installed';probe=@{status='not_ready'};started=0;downloads=0}
    function Get-SmlYomoriInstallState { $mock.state }
    function Get-SmlYomoriProbe { $mock.probe }
    function Start-SmlYomoriWizard([string]$Setup) {
        if ($Setup -eq $asset -or (Get-FileHash $Setup).Hash -ne $fixture.sha256) { throw 'Invalid staged file' }
        $mock.started++; $mock.state='installed'
    }
    function Receive-SmlAsset($Uri,$Source,$Version,$Asset,$Destination,$Cache) {
        $mock.downloads++; [IO.File]::WriteAllBytes($Destination,[byte[]](1,2,3))
    }
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'start_or_enable_mcp') { throw 'Reinstall risk' }
    $mock.state='incomplete'
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'installation_unconfirmed') { throw 'Broken registration' }
    $mock.state='absent'
    ExpectFailure { Invoke-SmlYomoriSetup x $asset $true '' } 'size or SHA-256'
    ExpectFailure { Invoke-SmlYomoriSetup x $missing $true '' } 'not found'
    $fixture=Describe $asset
    $fixture.filename='sml-fixture-' + [guid]::NewGuid().ToString('N') + '.exe'
    $fixture.url=$pin.url
    function Get-SmlYomoriAsset { $fixture }
    if ((Invoke-SmlYomoriSetup x '' $false '').status -ne 'installer_required') { throw 'Implicit network' }
    if ((Invoke-SmlYomoriSetup x $asset $false '').action -ne 'wizard_completed') { throw 'Local handoff' }
    $mock.state='absent'
    $null=Invoke-SmlYomoriSetup x '' $true ''
    $mock.probe=@{status='connected';control_allowed=$false;activity_input_tools_ready=$true;online=0}
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'authorization_required') { throw 'Missing consent' }
    $mock.probe.control_allowed=$true
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'channel_required') { throw 'Missing channel' }
    $mock.probe.online=1
    if ((Invoke-SmlYomoriSetup x '' $true '').status -ne 'online_channel_detected') { throw 'Online' }
    if ($mock.started -ne 2 -or $mock.downloads -ne 1) { throw 'Unexpected execution or network access' }
    Write-Host 'Yomori offline bootstrap checks passed.'
} finally { Remove-Item -LiteralPath $work -Recurse -Force }
