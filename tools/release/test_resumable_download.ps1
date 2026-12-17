# Run without network or real installer assets: powershell -File tools/release/test_resumable_download.ps1
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.Net.Http

$workspace = Join-Path ([IO.Path]::GetTempPath()) ('sml-resume-test-' + [guid]::NewGuid().ToString('N'))
$null = [IO.Directory]::CreateDirectory($workspace)
$cache = Join-Path $workspace 'persistent'
try {
    $tag = 'v1-preview'
    $text = 'abcdefghijklmnopqrstuvwxyz'
    $zip = Join-Path $workspace 'bundle.zip'
    $installer = Join-Path $workspace 'installer.ps1'
    [IO.File]::WriteAllText($zip, $text)
    [IO.File]::WriteAllText($installer, "throw 'StageOnly must not run this script'")
    $bundle = @{filename='bundle.zip'; size=$text.Length; sha256=(Get-FileHash -LiteralPath $zip).Hash}
    $manifest = Join-Path $workspace 'manifest.json'
    @{
        schema_version=1
        releases=@(@{
            version=$tag; channel='preview'; commit='a'*40; bundle=$bundle
            installer=@{
                filename='installer.ps1'; size=(Get-Item -LiteralPath $installer).Length
                sha256=(Get-FileHash -LiteralPath $installer).Hash
            }
        })
    } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $manifest
    $bootstrap = Join-Path (Split-Path -Parent $PSScriptRoot) 'Install-SaveMyLiver-FromManifest.ps1'
    $null = . $bootstrap -ManifestPath $manifest -Source offline -Directory $workspace -Version $tag -StageOnly

    $gh = 'https://release-assets.githubusercontent.com/github-production-release-asset'
    foreach ($suffix in @('', '-2e65be')) {
        Assert-SmlAssetUri ($gh + $suffix + '/1484202573/ab-cd?sig=fixture') github $tag 'bundle.zip' -Redirect
    }
    foreach ($bad in @('/999/ab-cd', '-2e65be/999/ab-cd', '/1484202573/ab-cd/more')) {
        try { Assert-SmlAssetUri ($gh + $bad) github $tag 'bundle.zip' -Redirect; throw 'Unexpected match' }
        catch { if ($_.Exception.Message -notmatch 'outside the official') { throw } }
    }
    try { Assert-SmlAssetUri ($gh + '/1484202573/ab-cd') github $tag 'bundle.zip'; throw 'Unexpected match' }
    catch { if ($_.Exception.Message -notmatch 'outside the official') { throw } }

    $cdn = 'https://foruda.gitee.com/attach_file/123/'
    Assert-SmlAssetUri ($cdn + 'savemyliver.zip') gitee $tag 'SaveMyLiver.zip' -Redirect
    foreach ($bad in @('saveMyLiver.zip', 'other.zip', 'savemyliver.zip.exe')) {
        try { Assert-SmlAssetUri ($cdn + $bad) gitee $tag 'SaveMyLiver.zip' -Redirect; throw 'Unexpected match' }
        catch { if ($_.Exception.Message -notmatch 'outside the official') { throw } }
    }
    $script:steps = [Collections.Generic.Queue[object]]::new()
    $script:requested = [Collections.Generic.List[string]]::new()
    function Send-SmlAssetRequest([object]$Client, [uri]$Uri, [Threading.CancellationToken]$Token) {
        if ($Uri.IdnHost -ne 'gitee.com') { throw 'Unexpected host.' }
        $range = $Client.DefaultRequestHeaders.Range
        $script:requested.Add([string]$range)
        if (-not $script:steps.Count) { throw 'Unexpected extra request.' }
        $item = $script:steps.Dequeue()
        $response = [Net.Http.HttpResponseMessage]::new([Net.HttpStatusCode]$item.code)
        if ($item.ContainsKey('body')) {
            $response.Content = [Net.Http.ByteArrayContent]::new([Text.Encoding]::UTF8.GetBytes($item.body))
            $response.Content.Headers.ContentLength = $item.length
        }
        if ($item.ContainsKey('from')) {
            $to = $text.Length - 1
            $response.Content.Headers.ContentRange = [Net.Http.Headers.ContentRangeHeaderValue]::new(
                [long]$item.from, [long]$to, [long]$text.Length)
        }
        return $response
    }

    $uri = [uri]"https://gitee.com/savemyliver/SaveMyLiver/releases/download/$tag/bundle.zip"
    $target = Join-Path $workspace 'received.zip'
    $arguments = @{Uri=$uri; Source='gitee'; Version=$tag; Asset=$bundle; Destination=$target; CacheDirectory=$cache}
    function Assert-Partial([int]$Size) {
        $partials = @(Get-ChildItem -LiteralPath $cache -Filter '*.part')
        if ($Size -eq 0 -and $partials.Count -eq 0) { return }
        if ($partials.Count -ne 1 -or $partials[0].Length -ne $Size) { throw "Expected $Size cached bytes." }
    }
    function Assert-VerifiedTarget {
        if ((Get-FileHash -LiteralPath $target).Hash -ne $bundle.sha256) { throw 'Downloaded asset differs.' }
        Remove-Item -LiteralPath $target
        Assert-Partial 0
    }
    function Start-InterruptedTransfer {
        $script:requested.Clear()
        $script:steps.Enqueue(@{code=200; body=$text.Substring(0, 5); length=$text.Length})
        $script:steps.Enqueue(@{code=503})
        $script:steps.Enqueue(@{code=503})
        try { Receive-SmlAsset @arguments; throw 'Expected an interrupted transfer.' }
        catch { if ($_.Exception.Data['SmlDownloadKind'] -ne 'Availability') { throw } }
        if (($script:requested -join ',') -ne ',bytes=5-,bytes=5-' -or $script:steps.Count) {
            throw 'Expected three bounded attempts including two range retries.'
        }
        if (Test-Path -LiteralPath $target) { throw 'Unverified output was staged.' }
        Assert-Partial 5
    }

    Start-InterruptedTransfer
    $script:steps.Enqueue(@{code=206; body=$text.Substring(5); length=$text.Length-5; from=5})
    Receive-SmlAsset @arguments
    Assert-VerifiedTarget

    Start-InterruptedTransfer
    $script:steps.Enqueue(@{code=200; body=$text; length=$text.Length})
    Receive-SmlAsset @arguments
    Assert-VerifiedTarget

    Start-InterruptedTransfer
    $script:steps.Enqueue(@{code=206; body=$text.Substring(4); length=$text.Length-4; from=4})
    try { Receive-SmlAsset @arguments; throw 'Expected an invalid range rejection.' }
    catch {
        if ($_.Exception.Data['SmlDownloadKind'] -or $_.Exception.Message -notmatch 'Invalid Content-Range') { throw }
    }
    Assert-Partial 0
    if (Test-Path -LiteralPath $target) { throw 'Invalid range produced an output.' }

    $script:steps.Enqueue(@{code=200; body=('x'*$text.Length); length=$text.Length})
    try { Receive-SmlAsset @arguments; throw 'Expected a hash mismatch.' }
    catch {
        if ($_.Exception.Data['SmlDownloadKind'] -or $_.Exception.Message -notmatch 'SHA-256') { throw }
    }
    Assert-Partial 0
    if (Test-Path -LiteralPath $target) { throw 'Incorrect hash produced an output.' }
    'Resumed download, ignored Range, invalid Content-Range, verified staging and no trust-error fallback passed.'
} finally { Remove-Item -LiteralPath $workspace -Recurse -Force }
