# Actual fresh-profile install from only the CI-built single offline archive.
# DNS blocking is restricted to the disposable GitHub-hosted Windows runner.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$ManifestPath,
    [Parameter(Mandatory = $true)][string]$OfflinePackage,
    [Parameter(Mandatory = $true)][string]$Version
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT' -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This network isolation check may only run on a disposable GitHub-hosted Windows runner.'
}
$bootstrap = (Resolve-Path (Join-Path $PSScriptRoot '../Install-SaveMyLiver-FromManifest.ps1')).Path
$manifest = (Resolve-Path -LiteralPath $ManifestPath).Path
$package = (Resolve-Path -LiteralPath $OfflinePackage).Path
$catalog = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
$selected = @($catalog.releases | Where-Object { $_.version -ceq $Version })
if ($selected.Count -ne 1) { throw 'Expected one local release candidate.' }

$work = Join-Path $env:RUNNER_TEMP ('sml-no-github-' + [guid]::NewGuid().ToString('N'))
$downloads = Join-Path $work 'Downloads'
$profileRoot = Join-Path $work 'fresh-user'
$null = New-Item -ItemType Directory -Path $downloads, $profileRoot -Force
Copy-Item -LiteralPath $package -Destination $downloads
$domains = @('github.com', 'www.github.com', 'api.github.com', 'raw.githubusercontent.com',
    'release-assets.githubusercontent.com', 'objects.githubusercontent.com',
    'github-releases.githubusercontent.com', 'codeload.github.com')
$hosts = Join-Path $env:SystemRoot 'System32/drivers/etc/hosts'
$original = [IO.File]::ReadAllBytes($hosts)
$didBlock = $false
$old = @{}
$controlled = @('LOCALAPPDATA','HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','NO_PROXY',
    'SAVEMYLIVER_HOME','SAVEMYLIVER_RESOURCE_ROOT','PYTHONHOME','PYTHONPATH')
foreach ($key in $controlled) { $old[$key] = [Environment]::GetEnvironmentVariable($key, 'Process') }
try {
    $didBlock = $true
    $rules = (($domains | ForEach-Object { "127.0.0.1 $_`r`n::1 $_" }) -join "`r`n")
    [IO.File]::AppendAllText($hosts, "`r`n# Temporary SaveMyLiver CI isolation`r`n$rules`r`n",
        [Text.Encoding]::ASCII)
    Clear-DnsClientCache
    foreach ($domain in $domains) {
        $ips = @([Net.Dns]::GetHostAddresses($domain))
        if ($ips.Count -eq 0 -or @($ips | Where-Object { -not [Net.IPAddress]::IsLoopback($_) }).Count) {
            throw "Could not verify that $domain is blocked."
        }
    }
    foreach ($key in @('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY')) {
        [Environment]::SetEnvironmentVariable($key, 'http://127.0.0.1:1', 'Process')
    }
    foreach ($key in @('NO_PROXY','SAVEMYLIVER_HOME','SAVEMYLIVER_RESOURCE_ROOT','PYTHONHOME','PYTHONPATH')) {
        [Environment]::SetEnvironmentVariable($key, $null, 'Process')
    }
    $env:LOCALAPPDATA = $profileRoot
    Push-Location $work
    try {
        # No installer, inner runtime ZIP, source checkout, or repository path in cwd.
        # The official outer package is discovered by its exact pinned filename.
        & $bootstrap -ManifestPath $manifest -Version $Version -Source domestic -DownloadDirectory $downloads
        $program = Join-Path $env:LOCALAPPDATA 'Programs/SaveMyLiver'
        $current = Get-Content -LiteralPath (Join-Path $program 'current.json') -Raw | ConvertFrom-Json
        if ($current.sha256 -ine $selected[0].bundle.sha256) { throw 'Installed a different runtime.' }
        $python = Join-Path $program "packages/$($current.package)/runtime/python.exe"
        $demo = & $python -m savemyliver.commands.product demo | ConvertFrom-Json
        if ($LASTEXITCODE -ne 0 -or $demo.status -ne 'succeeded' -or
            $demo.mode -ne 'simulation' -or $demo.input_sent -ne $false) { throw 'Offline demo failed.' }
        Write-Host 'Fresh Windows profile: single-file discovery, verified install and no-input demo passed with GitHub, API and CDN blocked.'
    }
    finally { Pop-Location }
}
finally {
    try {
        if ($didBlock) { [IO.File]::WriteAllBytes($hosts, $original); Clear-DnsClientCache }
    }
    finally {
        foreach ($key in $controlled) { [Environment]::SetEnvironmentVariable($key, $old[$key], 'Process') }
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
