# Run a reviewed local copy with an independently trusted official manifest.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ManifestPath,
    [Parameter(Mandatory)][string]$Version,
    [ValidateSet('domestic', 'gitee', 'github', 'offline')][string]$Source = 'domestic',
    [string]$Directory,
    [ValidateNotNullOrEmpty()][string]$OfflinePackage,
    [ValidateNotNullOrEmpty()][string]$DownloadDirectory,
    [ValidateNotNullOrEmpty()][string]$CacheDirectory,
    [switch]$ConfigurePi,
    [switch]$LaunchHud,
    [string]$PiAgentDir,
    [switch]$StageOnly
)

function Resolve-SmlLocalPath([string]$Path) {
    $resolved = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
    if ($resolved.StartsWith('\\') -or $resolved.StartsWith('//') -or
        [IO.DriveInfo]::new([IO.Path]::GetPathRoot($resolved)).DriveType -eq [IO.DriveType]::Network) {
        throw 'Use a local disk; network paths are not allowed.'
    }

    # A local-looking path must not traverse a symlink, junction or mounted share.
    $part = $resolved
    while ($part) {
        $item = Get-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Use a local path without symlinks, junctions or other reparse points.'
        }
        $part = [IO.Path]::GetDirectoryName($part)
    }
    return $resolved
}

function Read-SmlManifest([string]$Path) {
    $stream = [IO.File]::OpenRead((Resolve-SmlLocalPath $Path))
    try {
        if ($stream.Length -eq 0 -or $stream.Length -gt 1MB) {
            throw 'The release manifest is empty or exceeds 1 MiB.'
        }
        $reader = [IO.StreamReader]::new($stream, [Text.UTF8Encoding]::new($false, $true), $false)
        try {
            $manifest = $reader.ReadToEnd().TrimStart([char]0xFEFF) | ConvertFrom-Json
        } finally { $reader.Dispose() }
    } finally { $stream.Dispose() }

    if (($manifest.schema_version -isnot [int] -and $manifest.schema_version -isnot [long]) -or
        $manifest.schema_version -ne 1 -or $manifest.releases -isnot [array]) {
        throw 'Invalid release manifest: expected schema_version 1 and a releases array.'
    }
    return $manifest
}

function Assert-SmlAsset([object]$Asset, [string]$Extension, [long]$Limit) {
    if ($null -eq $Asset -or $Asset.filename -isnot [string] -or
        $Asset.filename -notmatch '^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,119}\z' -or
        $Asset.filename -match '^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])\.' -or
        -not $Asset.filename.EndsWith($Extension, [StringComparison]::OrdinalIgnoreCase) -or
        ($Asset.size -isnot [int] -and $Asset.size -isnot [long]) -or
        $Asset.size -le 0 -or $Asset.size -gt $Limit -or
        $Asset.sha256 -isnot [string] -or $Asset.sha256 -notmatch '^[a-fA-F0-9]{64}\z') {
        throw "Invalid manifest entry for a $Extension release asset."
    }
}

function Assert-SmlAssetUri(
    [uri]$Uri, [string]$Source, [string]$Version, [string]$Filename, [switch]$Redirect
) {
    if (-not $Uri.IsAbsoluteUri -or $Uri.Scheme -cne 'https' -or -not $Uri.IsDefaultPort -or
        $Uri.UserInfo -or $Uri.Fragment) {
        throw 'Release downloads require HTTPS on the default port with no credentials or fragment.'
    }
    $filenamePattern = [Regex]::Escape($Filename)
    $releaseSuffix = '/releases/download/' + [Regex]::Escape($Version) + '/' + $filenamePattern
    $allowed = if ($Source -eq 'gitee') {
        ($Uri.IdnHost -eq 'gitee.com' -and -not $Uri.Query -and
            $Uri.AbsolutePath -cmatch ('^/savemyliver/SaveMyLiver(?:' + $releaseSuffix +
                '|/attach_files/[0-9]+/download/' + $filenamePattern + ')\z')) -or
        ($Redirect -and $Uri.IdnHost -eq 'foruda.gitee.com' -and
            $Uri.AbsolutePath -cmatch ('^/attach_file/[0-9]+/(?:' + $filenamePattern + '|' + [Regex]::Escape($Filename.ToLowerInvariant()) + ')\z'))
    } elseif ($Source -eq 'github') {
        ($Uri.IdnHost -eq 'github.com' -and -not $Uri.Query -and
            $Uri.AbsolutePath -cmatch ('^/Tonkic/SaveMyLiver' + $releaseSuffix + '\z')) -or
        ($Redirect -and $Uri.IdnHost -in @('release-assets.githubusercontent.com', 'objects.githubusercontent.com') -and
            $Uri.AbsolutePath.StartsWith('/github-production-release-asset-'))
    } else { $false }
    if (-not $allowed) { throw "Download URL is outside the official $Source release location." }
}

function Send-SmlAssetRequest([object]$Client, [uri]$Uri, [Threading.CancellationToken]$Token) {
    $pending = $Client.GetAsync($Uri, [Net.Http.HttpCompletionOption]::ResponseHeadersRead, $Token)
    $pending.Wait($Token)
    return $pending.GetAwaiter().GetResult()
}

function New-SmlDownloadUnavailable([string]$Message) {
    $errorObject = [IO.IOException]::new($Message)
    $errorObject.Data['SmlDownloadKind'] = 'Availability'
    return $errorObject
}

function Test-SmlNetworkAvailability([Exception]$Reason, [switch]$ReadingBody) {
    $transient = $false
    while ($Reason) {
        if ($Reason -is [Security.Authentication.AuthenticationException]) { return $false }
        if ($Reason -is [Net.WebException]) {
            if ($Reason.Status -in @('ConnectFailure', 'NameResolutionFailure', 'Timeout',
                    'ReceiveFailure', 'SendFailure', 'ConnectionClosed', 'KeepAliveFailure', 'PipelineFailure')) {
                $transient = $true
            } else { return $false }
        }
        # PowerShell 5.1 does not expose the .NET 8 HttpRequestError enum.
        $kind = $Reason.PSObject.Properties['HttpRequestError']
        if ($kind -and $kind.Value -in @('SecureConnectionError', 'InvalidResponse', 'HttpProtocolError')) { return $false }
        if (($kind -and $kind.Value -in @('NameResolutionError', 'ConnectionError', 'ResponseEnded')) -or
            $Reason -is [OperationCanceledException] -or $Reason -is [TimeoutException] -or
            $Reason -is [Net.Sockets.SocketException] -or
            ($ReadingBody -and $Reason -is [IO.IOException])) { $transient = $true }
        $Reason = $Reason.InnerException
    }
    return $transient
}

function Receive-SmlAssetResponse(
    [object]$Client, [uri]$Uri, [string]$Source, [string]$Version, [object]$Asset,
    [IO.Stream]$Part, [Threading.CancellationToken]$Token
) {
    $offset = $Part.Length
    $Client.DefaultRequestHeaders.Range = if ($offset -gt 0) {
        [Net.Http.Headers.RangeHeaderValue]::new($offset, $null)
    } else { $null }

    for ($hop = 0; $hop -le 5; $hop++) {
        Assert-SmlAssetUri $Uri $Source $Version $Asset.filename -Redirect:($hop -gt 0)
        try { $response = Send-SmlAssetRequest $Client $Uri $Token }
        catch {
            # Do not expose CDN query strings, which may contain signed credentials.
            if (Test-SmlNetworkAvailability $_.Exception) {
                throw (New-SmlDownloadUnavailable "Could not download $($Asset.filename) from $Source.")
            }
            throw "Release request failed at $Source (TLS or unexpected transport error)."
        }
        try {
            $code = [int]$response.StatusCode
            if ($code -in 301, 302, 303, 307, 308) {
                if ($hop -eq 5 -or $null -eq $response.Headers.Location) {
                    throw 'Release download redirected too many times or supplied no redirect target.'
                }
                $Uri = [uri]::new($Uri, $response.Headers.Location)
                continue
            }
            if ($code -in 401, 403, 404, 408, 410, 429, 500, 502, 503, 504) {
                throw (New-SmlDownloadUnavailable "Could not download $($Asset.filename) from ${Source}: HTTP $code.")
            }
            if ($code -notin 200, 206 -or $null -eq $response.Content) {
                throw "Unexpected release download response from ${Source}: HTTP $code."
            }
            $headers = $response.Content.Headers
            if (@($headers.ContentEncoding | Where-Object { $_ -ine 'identity' }).Count) {
                throw 'Unexpected content encoding in release download.'
            }
            $range = $headers.ContentRange
            if ($code -eq 206) {
                if ($offset -eq 0 -or $null -eq $range -or $range.Unit -ine 'bytes' -or
                    $range.From -ne $offset -or $range.To -ne ($Asset.size - 1) -or $range.Length -ne $Asset.size) {
                    throw 'Invalid Content-Range for resumed release download.'
                }
            } else {
                if ($headers.Contains('Content-Range')) { throw 'Unexpected Content-Range for a full release download.' }
                $offset = 0 # If the CDN ignores Range, safely restart from zero.
            }
            $expected = $Asset.size - $offset
            if (($headers.Contains('Content-Length') -or $null -ne $headers.ContentLength) -and
                $headers.ContentLength -ne $expected) {
                throw "Download size does not match the manifest: $($Asset.filename)."
            }
            try {
                $pending = $response.Content.ReadAsStreamAsync()
                $pending.Wait($Token)
                $body = $pending.GetAwaiter().GetResult()
            } catch {
                if (Test-SmlNetworkAvailability $_.Exception) {
                    throw (New-SmlDownloadUnavailable "Could not open download stream for $($Asset.filename).")
                }
                throw "Unexpected download stream error for $($Asset.filename)."
            }

            if ($offset -eq 0) { $Part.SetLength(0) }
            $Part.Position = $offset
            $buffer = [byte[]]::new(65536)
            $total = 0L
            while ($true) {
                try {
                    $pending = $body.ReadAsync($buffer, 0, $buffer.Length, $Token)
                    $pending.Wait($Token)
                    $count = $pending.GetAwaiter().GetResult()
                } catch {
                    if (Test-SmlNetworkAvailability $_.Exception -ReadingBody) {
                        throw (New-SmlDownloadUnavailable "Download was interrupted: $($Asset.filename).")
                    }
                    throw "Unexpected download stream error for $($Asset.filename)."
                }
                if ($count -eq 0) { break }
                $total += $count
                if ($total -gt $expected) { throw "Download is larger than expected: $($Asset.filename)." }
                $Part.Write($buffer, 0, $count)
            }
            if ($total -ne $expected) {
                throw (New-SmlDownloadUnavailable "Download was incomplete: $($Asset.filename).")
            }
            return
        } finally { $response.Dispose() }
    }
}

function Receive-SmlAsset(
    [uri]$Uri, [string]$Source, [string]$Version, [object]$Asset, [string]$Destination,
    [string]$CacheDirectory
) {
    Assert-SmlAssetUri $Uri $Source $Version $Asset.filename
    Add-Type -AssemblyName System.Net.Http
    if (-not $CacheDirectory) {
        $base = Split-Path -Parent (Split-Path -Parent $Destination)
        $CacheDirectory = Join-Path $base '.savemyliver-downloads'
    }
    $cache = Resolve-SmlLocalPath $CacheDirectory
    $null = [IO.Directory]::CreateDirectory($cache)
    $keyText = "$($Asset.sha256.ToLowerInvariant())|${Source}|$($Uri.AbsoluteUri)"
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $key = ([BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($keyText)))).Replace('-', '').ToLowerInvariant()
    } finally { $sha.Dispose() }
    $partial = Resolve-SmlLocalPath (Join-Path $cache ($key + '.part'))

    $part = [IO.File]::Open($partial, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::Delete)
    $keepPart = $false
    $deadline = $null
    $client = $null
    $handler = $null
    try {
        if ($part.Length -gt $Asset.size) { throw "Cached download is larger than expected: $($Asset.filename)." }
        $handler = [Net.Http.HttpClientHandler]::new()
        $handler.AllowAutoRedirect = $false
        $handler.UseProxy = $false
        $handler.UseCookies = $false
        $client = [Net.Http.HttpClient]::new($handler)
        $client.DefaultRequestHeaders.AcceptEncoding.ParseAdd('identity')
        $deadline = [Threading.CancellationTokenSource]::new([TimeSpan]::FromMinutes(10))
        for ($attempt = 1; $part.Length -lt $Asset.size -and $attempt -le 3; $attempt++) {
            try {
                Receive-SmlAssetResponse $client $Uri $Source $Version $Asset $part $deadline.Token
            } catch {
                if ($_.Exception.Data['SmlDownloadKind'] -ne 'Availability') { throw }
                if ($part.Length -eq $Asset.size) { break } # Check a complete body even if EOF was interrupted.
                if ($attempt -eq 3 -or $deadline.IsCancellationRequested) {
                    $keepPart = $part.Length -gt 0
                    throw
                }
                Start-Sleep -Milliseconds (250 * $attempt)
            }
        }
        $part.Position = 0
        if ($part.Length -ne $Asset.size -or (Get-FileHash -InputStream $part -Algorithm SHA256).Hash -ine $Asset.sha256) {
            throw "Release asset does not match the manifest (size or SHA-256): $($Asset.filename)."
        }
        $part.Position = 0
        $file = [IO.File]::Open($Destination, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
        try { $part.CopyTo($file) } finally { $file.Dispose() }
    } finally {
        if ($deadline) { $deadline.Dispose() }
        if ($client) { $client.Dispose() } elseif ($handler) { $handler.Dispose() }
        try { if (-not $keepPart) { [IO.File]::Delete($partial) } } finally { $part.Dispose() }
    }
}

function Open-SmlVerifiedAsset([string]$Path, [object]$Asset) {
    $stream = [IO.File]::OpenRead((Resolve-SmlLocalPath $Path))
    try {
        if ($stream.Length -ne $Asset.size -or
            (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ine $Asset.sha256) {
            throw "Release asset does not match the manifest (size or SHA-256): $($Asset.filename)."
        }
        return $stream
    } catch {
        $stream.Dispose()
        throw
    }
}

function Get-SmlManifestField([object]$Row, [string]$Name) {
    # Preview 1 and previously pinned manifests have no offline_package field.
    if ($null -ne $Row -and $Row.PSObject.Properties[$Name]) {
        return ,$Row.$Name
    }
}

function Get-SmlLocalPackage(
    [object]$Release, [string]$OfflinePackage, [string]$DownloadDirectory, [bool]$AllowHandoff
) {
    $asset = Get-SmlManifestField $Release 'offline_package'
    if ($null -eq $asset) {
        throw 'No verified domestic single ZIP is registered. Use -Source offline -Directory with the two original files, or explicitly choose -Source github.'
    }
    if ($OfflinePackage) {
        return @{ path = Resolve-SmlLocalPath $OfflinePackage }
    }

    if (-not $DownloadDirectory) { $DownloadDirectory = Join-Path $HOME 'Downloads' }
    $folder = Resolve-SmlLocalPath $DownloadDirectory
    $candidate = Resolve-SmlLocalPath (Join-Path $folder $asset.filename)
    # Never search recursively, select "most recent", or guess a browser renamed copy.
    if (Test-Path -LiteralPath $candidate) {
        $item = Get-Item -LiteralPath $candidate -Force
        if ($item.PSIsContainer -or $item.Name -cne $asset.filename) {
            throw 'Expected a local file with the exact offline package name.'
        }
        return @{ path = $candidate }
    }
    $lanzou = Get-SmlManifestField $Release.sources 'lanzou'
    if (-not $AllowHandoff -or $null -eq $lanzou) {
        throw "Verified single ZIP not found: $($asset.filename). Use -OfflinePackage with a local copy, or -Source offline -Directory with the two original files."
    }
    $page = Get-SmlManifestField $lanzou 'page'
    # Return a reviewed public share page only. No browser launch, cookies, PIN or resolver.
    # Only the official SaveMyLiver host is supported on lanzoul.com.
    if ($page -isnot [string] -or $page.Length -gt 512 -or
        $page -cnotmatch '^https://(?:(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)*lanzou[ix]?\.com|savemyliver\.lanzoul\.com)/[a-zA-Z0-9_-]+(?:/[a-zA-Z0-9_-]+)*/?\z') {
        throw 'Expected a verified HTTPS Lanzou share page without credentials, port, query, or fragment.'
    }
    return @{ handoff = [ordered]@{
        status = 'manual_download_required'
        version = $Release.version
        source = 'lanzou'
        page = $page
        filename = $asset.filename
        size = $asset.size
        sha256 = $asset.sha256
        download_directory = $folder
        next = 'Download in a browser. Rerun with -Source offline -DownloadDirectory <folder> or -OfflinePackage <path>. No installer has run.'
    } }
}

function Expand-SmlOfflinePackage([string]$Path, [object]$Release, [string]$Staging) {
    # Verify the outer bytes before opening any ZIP structure. Only ever write the
    # two pinned files by their known names; never trust or execute the sidecars.
    Add-Type -AssemblyName System.IO.Compression
    $outer = Open-SmlVerifiedAsset $Path $Release.offline_package
    try {
        # Bound central directory allocation before ZipArchive enumerates entries.
        # The four-file distribution format has no ZIP64, comment or split volumes.
        if ($outer.Length -lt 22) { throw 'Truncated offline package.' }
        $outer.Position = $outer.Length - 22
        $reader = [IO.BinaryReader]::new($outer, [Text.Encoding]::UTF8, $true)
        try {
            if ($reader.ReadUInt32() -ne 0x06054b50 -or $reader.ReadUInt32() -ne 0 -or
                $reader.ReadUInt16() -ne 4 -or $reader.ReadUInt16() -ne 4) {
                throw 'Expected a single offline ZIP with exactly four files.'
            }
            $directoryBytes = $reader.ReadUInt32()
            $offset = $reader.ReadUInt32()
            if ($directoryBytes -gt 16KB -or [long]$offset + $directoryBytes -ne $outer.Length - 22 -or
                $reader.ReadUInt16() -ne 0) {
                throw 'Unexpected offline ZIP directory or trailer.'
            }
        } finally { $reader.Dispose() }
        $outer.Position = 0
        $zip = [IO.Compression.ZipArchive]::new($outer, [IO.Compression.ZipArchiveMode]::Read, $true)
        try {
            $expected = @('Install-SaveMyLiver.ps1', $Release.bundle.filename, 'SHA256SUMS.txt', 'INSTALL.zh-CN.txt')
            $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
            if ($zip.Entries.Count -ne 4 -or $Release.installer.filename -cne $expected[0]) {
                throw 'Invalid offline file set.'
            }
            foreach ($entry in $zip.Entries) {
                $name = $entry.FullName
                $kind = ($entry.ExternalAttributes -shr 16) -band 0xf000
                if ([Array]::IndexOf($expected, $name) -lt 0 -or -not $seen.Add($name) -or
                    $kind -notin @(0, 0x8000) -or ($entry.ExternalAttributes -band 0x410)) {
                    throw 'Unexpected, linked, duplicate or non-root offline ZIP entry.'
                }
                if ($entry.Length -le 0 -or
                    ($name -ceq $expected[0] -and $entry.Length -ne $Release.installer.size) -or
                    ($name -ceq $expected[1] -and $entry.Length -ne $Release.bundle.size) -or
                    ($name -cin $expected[2..3] -and $entry.Length -gt 1MB)) {
                    throw 'Offline ZIP member exceeds its expected size.'
                }
            }
            $buffer = [byte[]]::new(65536)
            foreach ($name in $expected[0..1]) {
                $entry = $zip.GetEntry($name)
                $inputStream = $entry.Open()
                try {
                    $target = Resolve-SmlLocalPath (Join-Path $Staging $name)
                    $output = [IO.File]::Open($target, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
                    try {
                        $left = $entry.Length
                        while ($left -gt 0) {
                            $count = $inputStream.Read($buffer, 0, [int][Math]::Min([long]$buffer.Length, $left))
                            if ($count -le 0) { throw 'Truncated offline ZIP member.' }
                            $output.Write($buffer, 0, $count)
                            $left -= $count
                        }
                        if ($inputStream.ReadByte() -ne -1) { throw 'Oversized offline ZIP member.' }
                    } finally { $output.Dispose() }
                } finally { $inputStream.Dispose() }
            }
        } finally { $zip.Dispose() }
    } finally { $outer.Dispose() }
}

function Invoke-SaveMyLiverManifestBootstrap {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][string]$ManifestPath,
        [Parameter(Mandatory)][string]$Version,
        [ValidateSet('domestic', 'gitee', 'github', 'offline')][string]$Source = 'domestic',
        [string]$Directory,
        [ValidateNotNullOrEmpty()][string]$OfflinePackage,
        [ValidateNotNullOrEmpty()][string]$DownloadDirectory,
        [ValidateNotNullOrEmpty()][string]$CacheDirectory,
        [switch]$ConfigurePi,
        [switch]$LaunchHud,
        [string]$PiAgentDir,
        [switch]$StageOnly
    )
    $ErrorActionPreference = 'Stop'
    Set-StrictMode -Version Latest
    if ($Version -cnotmatch '^v[0-9][a-zA-Z0-9._-]{0,79}\z') { throw 'Specify an exact release tag, for example v0.1.0-preview.' }
    $manifest = Read-SmlManifest $ManifestPath
    $matching = @($manifest.releases | Where-Object { $_.version -ceq $Version })
    if ($matching.Count -ne 1) { throw 'The requested version must appear exactly once in the manifest.' }
    $release = $matching[0]
    if ($release.channel -cnotin @('preview', 'stable') -or $release.commit -notmatch '^[a-fA-F0-9]{40}\z') {
        throw 'Invalid release channel or commit in the manifest.'
    }
    Assert-SmlAsset $release.installer '.ps1' 2MB
    Assert-SmlAsset $release.bundle '.zip' 700000000

    $Source = $Source.ToLowerInvariant()
    if (($OfflinePackage -and $DownloadDirectory) -or
        ($Source -in @('github', 'gitee') -and ($OfflinePackage -or $DownloadDirectory))) {
        throw 'Use one local file or download directory with domestic/offline mode only.'
    }
    $asset = Get-SmlManifestField $release 'offline_package'
    if ($null -ne $asset) {
        Assert-SmlAsset $asset '.zip' 100000000
        if ($asset.filename -eq $release.bundle.filename) { throw 'The outer and inner ZIP names must differ.' }
    }
    $pairOnDisk = $Source -eq 'offline' -and $Directory -and -not ($OfflinePackage -or $DownloadDirectory)
    $provider = if ($Source -eq 'domestic') { 'gitee' } else { $Source }
    $remote = $Source -ne 'offline' -and -not $OfflinePackage
    $single = $false
    if ($remote) {
        $urls = Get-SmlManifestField $release.sources $provider
        $outerUrl = Get-SmlManifestField $urls 'offline'
        $installerUrl = Get-SmlManifestField $urls 'installer'
        $bundleUrl = Get-SmlManifestField $urls 'bundle'
        if ($null -ne $outerUrl -and ($Source -eq 'domestic' -or $null -eq $installerUrl)) {
            if ($null -eq $asset -or $outerUrl -isnot [string]) { throw 'Incomplete offline ZIP metadata.' }
            $outerUri = [uri]$outerUrl
            Assert-SmlAssetUri $outerUri $provider $Version $asset.filename
            $single = $true
        } elseif ($null -ne $installerUrl -or $null -ne $bundleUrl) {
            if ($installerUrl -isnot [string] -or $bundleUrl -isnot [string]) {
                throw "Invalid $provider release pair in manifest."
            }
            $installerUri = [uri]$installerUrl
            $bundleUri = [uri]$bundleUrl
            Assert-SmlAssetUri $installerUri $provider $Version $release.installer.filename
            Assert-SmlAssetUri $bundleUri $provider $Version $release.bundle.filename
        } elseif ($Source -eq 'domestic' -and ($null -eq $urls -or $urls -is [pscustomobject])) {
            $remote = $false
        } else {
            throw "The manifest has no verified $provider assets for this version."
        }
    }
    if ($pairOnDisk) {
        $staging = Resolve-SmlLocalPath $Directory
    } else {
        $base = if ($Directory) { Resolve-SmlLocalPath $Directory } else { Resolve-SmlLocalPath ([IO.Path]::GetTempPath()) }
        $staging = Join-Path $base ('SaveMyLiver-' + [guid]::NewGuid().ToString('N'))
        $null = [IO.Directory]::CreateDirectory($staging)
    }
    $keepStaging = $false
    $installerLock = $null
    $bundleLock = $null
    $downloaded = $null
    $installerPath = Join-Path $staging $release.installer.filename
    $bundlePath = Join-Path $staging $release.bundle.filename
    try {
        if ($remote) {
            $cacheArgs = @{}
            if ($CacheDirectory) { $cacheArgs.CacheDirectory = $CacheDirectory }
            try {
                if ($single) {
                    $downloaded = Join-Path $staging $asset.filename
                    Receive-SmlAsset $outerUri $provider $Version $asset $downloaded @cacheArgs
                } else {
                    Receive-SmlAsset $installerUri $provider $Version $release.installer $installerPath @cacheArgs
                    $installerLock = Open-SmlVerifiedAsset $installerPath $release.installer
                    Receive-SmlAsset $bundleUri $provider $Version $release.bundle $bundlePath @cacheArgs
                }
            } catch {
                if ($Source -ne 'domestic' -or $_.Exception.Data['SmlDownloadKind'] -ne 'Availability') { throw }
                if ($installerLock) { $installerLock.Dispose(); $installerLock = $null }
                Remove-Item -LiteralPath $installerPath, $bundlePath -Force -ErrorAction SilentlyContinue
                $remote = $false
            }
        }
        if (-not $remote -and -not $pairOnDisk) {
            $local = Get-SmlLocalPackage $release $OfflinePackage $DownloadDirectory ($Source -eq 'domestic')
            if ($local.ContainsKey('handoff')) {
                $local.handoff | ConvertTo-Json -Compress
                return
            }
            $provider = 'offline'
            Expand-SmlOfflinePackage $local.path $release $staging
        } elseif ($single) {
            Expand-SmlOfflinePackage $downloaded $release $staging
        }
        # Keep both verified files open with read sharing only until the installer finishes.
        if (-not $installerLock) { $installerLock = Open-SmlVerifiedAsset $installerPath $release.installer }
        $bundleLock = Open-SmlVerifiedAsset $bundlePath $release.bundle
        if ($StageOnly) {
            $keepStaging = $true
            [ordered]@{
                version = $Version
                source = $provider
                installer_path = $installerPath
                bundle_path = $bundlePath
            } | ConvertTo-Json -Compress
            return
        }
        $installArgs = @{
            ZipPath = $bundlePath
            Sha256 = $release.bundle.sha256
            ConfigurePi = $ConfigurePi
            LaunchHud = $LaunchHud
        }
        if ($PiAgentDir) { $installArgs.PiAgentDir = $PiAgentDir }
        & $installerPath @installArgs
        $keepStaging = [bool]$Directory
    } finally {
        if ($bundleLock) { $bundleLock.Dispose() }
        if ($installerLock) { $installerLock.Dispose() }
        if ($downloaded) { Remove-Item -LiteralPath $downloaded -Force -ErrorAction SilentlyContinue }
        if (-not $pairOnDisk -and -not $keepStaging) {
            Remove-Item -LiteralPath $installerPath, $bundlePath -Force -ErrorAction SilentlyContinue
            # Delete only the directory we created, and only if empty.
            try { [IO.Directory]::Delete($staging) } catch [IO.IOException] {}
        }
    }
}

Invoke-SaveMyLiverManifestBootstrap @PSBoundParameters
