# SaveMyLiver Windows x64 per-user installation. Run a reviewed local copy of this file.
[CmdletBinding(DefaultParameterSetName='Release')]
param(
    [Parameter(ParameterSetName='Release')][string]$Version,
    [Parameter(ParameterSetName='Archive', Mandatory)][string]$ZipPath,
    [Parameter(ParameterSetName='Archive', Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$Sha256,
    [Parameter(ParameterSetName='Remove', Mandatory)][switch]$Uninstall,
    [switch]$ConfigurePi,
    [switch]$LaunchHud,
    [switch]$Repair,
    [string]$PiAgentDir
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT' -or -not [Environment]::Is64BitOperatingSystem) {
    throw 'This preview supports Windows x64.'
}
$architecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($architecture -ne 'AMD64') { throw 'This preview supports Windows x64, not ARM64.' }

$root = Join-Path $env:LOCALAPPDATA 'Programs\SaveMyLiver'
$productHome = Join-Path $env:LOCALAPPDATA 'SaveMyLiver'
$pointer = Join-Path $root 'current.json'
$packages = Join-Path $root 'packages'
$temporary = $null
$removePi = $Uninstall -and ($ConfigurePi -or $PiAgentDir -or
    (Test-Path -LiteralPath (Join-Path $productHome 'local\pi-skills.json')))
$script:ConvertArgs = @()
if ($PiAgentDir) { $script:ConvertArgs += @('--pi-dir', $PiAgentDir) }

function Product([string]$package, [string[]]$productArgs) {
    $exe = Join-Path $package 'runtime\python.exe'
    $resources = Join-Path $package 'resources'
    $piArgs = $script:ConvertArgs
    & $exe -X utf8 -B -m savemyliver.commands.product --home $productHome --resources $resources @piArgs @productArgs
    if ($LASTEXITCODE -ne 0) { throw "SaveMyLiver product action failed (exit $LASTEXITCODE)." }
}

function Assert-BundlePayload([string]$packagePath, [string]$expectedManifest) {
    $manifestPath = Join-Path $packagePath 'bundle-manifest.json'
    if ($expectedManifest -notmatch '^[0-9a-f]{64}$' -or
        (Get-FileHash -LiteralPath $manifestPath -Algorithm SHA256).Hash.ToLowerInvariant() -ne $expectedManifest) {
        throw 'Installed manifest does not match the trusted bundle. Repair from a verified ZIP.'
    }
    $manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($manifest.schema_version -ne 1 -or $manifest.product -ne 'SaveMyLiver' -or $manifest.platform -ne 'windows-x64') {
        throw 'Package manifest identifies an unexpected product or platform.'
    }
    $expected = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
    $null = $expected.Add('bundle-manifest.json')
    $null = $expected.Add('.savemyliver-package')
    foreach ($field in $manifest.files.PSObject.Properties) {
        $relative = $field.Name
        if (-not $relative -or $relative.StartsWith('/') -or $relative.Contains([char]92) -or $relative.Contains(':') -or
            @($relative.Split('/') | Where-Object { -not $_ -or $_ -in '.', '..' }).Count -ne 0 -or
            -not $expected.Add($relative)) { throw 'Invalid file path in trusted manifest.' }
        $item = Get-Item -LiteralPath (Join-Path $packagePath $relative)
        if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
            $item.Length -ne $field.Value.size -or
            (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -ne $field.Value.sha256) {
            throw "Installed file failed integrity verification: $relative. Repair from a verified ZIP."
        }
    }
    foreach ($item in Get-ChildItem -LiteralPath $packagePath -Force -Recurse) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Installed payload contains a link.' }
        if ($item.PSIsContainer) { continue }
        $relative = $item.FullName.Substring($packagePath.Length + 1).Replace('\','/')
        if (-not $expected.Contains($relative)) { throw "Unexpected file in installed payload: $relative." }
    }
}

function Get-BundleManifestHash([string]$archive) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $entry = $zip.GetEntry('bundle-manifest.json')
        if ($null -eq $entry -or $entry.Length -gt 8000000) { throw 'Trusted bundle manifest is missing or too large.' }
        $stream = $entry.Open()
        $sha = [Security.Cryptography.SHA256]::Create()
        try { return ([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-', '').ToLowerInvariant() }
        finally { $stream.Dispose(); $sha.Dispose() }
    } finally { $zip.Dispose() }
}

function Read-CurrentPath {
    if (-not (Test-Path -LiteralPath $pointer -PathType Leaf)) { return $null }
    $selected = Get-Content -LiteralPath $pointer -Raw | ConvertFrom-Json
    if ($selected.package -notmatch '^package-[0-9a-f]{16}$') { throw 'Invalid current package marker.' }
    $path = Join-Path $packages $selected.package
    if (-not (Test-Path -LiteralPath (Join-Path $path '.savemyliver-package') -PathType Leaf)) {
        throw 'Previous package ownership could not be verified.'
    }
    if ($removePi) {
        if (-not $selected.PSObject.Properties['manifestSha256']) { throw 'Repair the installed bundle before unregistering Pi.' }
        Assert-BundlePayload $path $selected.manifestSha256
    }
    return $path
}

function Expand-ValidatedZip([string]$archive, [string]$destination) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        if ($zip.Entries.Count -gt 40000) { throw 'Bundle has too many files.' }
        $seen = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
        [long]$total = 0
        foreach ($item in $zip.Entries) {
            $name = $item.FullName.Replace('\','/').TrimEnd('/')
            $parts = $name.Split('/')
            if (-not $name -or $name.StartsWith('/') -or $name.Contains(':') -or
                @($parts | Where-Object { -not $_ -or $_ -in '.', '..' -or $_ -match '[ .]$|^(CON|NUL|PRN|AUX|COM[1-9]|LPT[1-9])(?:\.|$)' }).Count -gt 0 -or
                -not $seen.Add($name) -or (($item.ExternalAttributes -shr 16) -band 0xF000) -eq 0xA000) {
                throw 'Unsafe or conflicting bundle path.'
            }
            $total += $item.Length
            if ($total -gt 2000000000L) { throw 'Unpacked bundle exceeds its safety limit.' }
        }
    } finally { $zip.Dispose() }
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $destination)
}

try {
    if ($Uninstall) {
        $existing = Read-CurrentPath
        if (-not $existing) { Write-Output 'SaveMyLiver is not registered as installed.'; return }
        if ($removePi) {
            try { Product $existing @('pi', '--remove-all', '--apply') }
            catch {
                throw "Pi cleanup did not finish. The runtime and retry records were kept. Correct the reported configuration or permissions and rerun -Uninstall. $($_.Exception.Message)"
            }
        }
        foreach ($entry in Get-ChildItem -LiteralPath $packages -Directory) {
            $marker = Join-Path $entry.FullName '.savemyliver-package'
            if ($entry.Name -match '^package-[0-9a-f]{16}$' -and -not ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) -and
                (Test-Path -LiteralPath $marker -PathType Leaf)) {
                Remove-Item -LiteralPath $entry.FullName -Recurse -Force
            }
        }
        Remove-Item -LiteralPath $pointer -Force
        Write-Output 'Removed managed program files. User configuration, packages, models and runs were kept.'
        return
    }

    if ($PSCmdlet.ParameterSetName -eq 'Release') {
        if ($Version -and $Version -notmatch '^[a-zA-Z0-9][a-zA-Z0-9._-]{0,79}$') { throw 'Invalid release tag.' }
        $tail = if ($Version) { "tags/$Version" } else { 'latest' }
        $release = Invoke-RestMethod -Uri "https://api.github.com/repos/Tonkic/SaveMyLiver/releases/$tail" -TimeoutSec 30
        if ($release.draft) { throw 'Draft releases are not installable.' }
        $assets = @($release.assets | Where-Object { $_.name -match '^SaveMyLiver[-._].*windows[-._]x64\.zip$' })
        if ($assets.Count -ne 1 -or -not $assets[0].PSObject.Properties['digest'] -or
            $assets[0].digest -notmatch '^sha256:([0-9a-fA-F]{64})$') {
            throw 'No unique official Windows x64 ZIP with published SHA-256. Use a verified build ZIP in offline mode.'
        }
        $Sha256 = $Matches[1]
        $asset = $assets[0]
        $escapedTag = [Uri]::EscapeDataString([string]$release.tag_name)
        $expectedUrl = "https://github.com/Tonkic/SaveMyLiver/releases/download/$escapedTag/$($asset.name)"
        if ($asset.browser_download_url -cne $expectedUrl -or $asset.size -le 0 -or $asset.size -gt 700000000) {
            throw 'The release asset has an unexpected origin or size.'
        }
        $temporary = Join-Path ([IO.Path]::GetTempPath()) ("savemyliver-" + [Guid]::NewGuid().ToString('N') + '.zip')
        Invoke-WebRequest -Uri $expectedUrl -OutFile $temporary -UseBasicParsing -TimeoutSec 300
        $ZipPath = $temporary
    }
    if ((Get-Item -LiteralPath $ZipPath).Length -gt 700000000) { throw 'Bundle is too large.' }
    $actual = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $Sha256.ToLowerInvariant()) { throw 'Bundle SHA-256 mismatch. Nothing was installed.' }
    $manifestHash = Get-BundleManifestHash $ZipPath
    $packageName = 'package-' + $actual.Substring(0,16)
    $package = Join-Path $packages $packageName
    $marker = Join-Path $package '.savemyliver-package'
    $null = New-Item -ItemType Directory -Path $packages -Force
    $exists = Test-Path -LiteralPath $package
    if ($exists -and (-not (Test-Path -LiteralPath $marker -PathType Leaf) -or
        (Get-Content -LiteralPath $marker -Raw).Trim() -ne $actual)) {
        throw 'An unrecognized directory occupies the managed package path.'
    }
    if (-not $exists -or $Repair) {
        $stage = Join-Path $packages ('.stage-' + [Guid]::NewGuid().ToString('N'))
        try {
            Expand-ValidatedZip $ZipPath $stage
            foreach ($required in @('runtime\python.exe','resources\event_packs','resources\game_packs','resources\skills','savemyliver-hud.exe')) {
                if (-not (Test-Path -LiteralPath (Join-Path $stage $required))) { throw "Bundle is missing $required." }
            }
            Assert-BundlePayload $stage $manifestHash
            Set-Content -LiteralPath (Join-Path $stage '.savemyliver-package') -Value $actual -Encoding Ascii
            if ($exists) {
                $backup = Join-Path $packages ('.backup-' + [Guid]::NewGuid().ToString('N'))
                Move-Item -LiteralPath $package -Destination $backup
                try { Move-Item -LiteralPath $stage -Destination $package }
                catch { Move-Item -LiteralPath $backup -Destination $package; throw }
                Remove-Item -LiteralPath $backup -Recurse -Force
            } else {
                Move-Item -LiteralPath $stage -Destination $package
            }
        } finally {
            if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
        }
    }
    if ($exists -and -not $Repair) { Assert-BundlePayload $package $manifestHash }
    Product $package @('doctor', '--json', '--probe-yomori')
    $pointerTemp = Join-Path $root ('.current-' + [Guid]::NewGuid().ToString('N'))
    $pointerBackup = Join-Path $root ('.previous-pointer-' + [Guid]::NewGuid().ToString('N'))
    try {
        @{package=$packageName; sha256=$actual; manifestSha256=$manifestHash} | ConvertTo-Json -Compress | Set-Content -LiteralPath $pointerTemp -Encoding Ascii
        if (Test-Path -LiteralPath $pointer) { [IO.File]::Replace($pointerTemp, $pointer, $pointerBackup) }
        else { [IO.File]::Move($pointerTemp, $pointer) }
    } finally {
        if (Test-Path -LiteralPath $pointerTemp) { Remove-Item -LiteralPath $pointerTemp -Force }
        if ((Test-Path -LiteralPath $pointer) -and (Test-Path -LiteralPath $pointerBackup)) {
            Remove-Item -LiteralPath $pointerBackup -Force
        }
    }
    if ($ConfigurePi) { Product $package @('pi', '--apply') }
    else { Product $package @('pi') }
    if ($LaunchHud) {
        $priorHome = $env:SAVEMYLIVER_HOME
        try {
            $env:SAVEMYLIVER_HOME = $productHome
            Start-Process -FilePath (Join-Path $package 'savemyliver-hud.exe') -WorkingDirectory $package
        } finally { $env:SAVEMYLIVER_HOME = $priorHome }
    }
} finally {
    if ($temporary -and (Test-Path -LiteralPath $temporary)) { Remove-Item -LiteralPath $temporary -Force }
}
