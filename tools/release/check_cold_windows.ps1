# Run only on a disposable Windows x64 guest. Does not change networking,
# install Yomori, obtain credentials, start a game, or confirm any GUI permission.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('baseline','install','resume')][string]$Phase,
    [Parameter(Mandatory)][string]$EvidenceDirectory,
    [string]$Manifest, [string]$Bootstrap, [string]$OfflinePackage,
    [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ManifestSha256,
    [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$BootstrapSha256,
    [string]$Version, [switch]$DisposableGuest,
    [switch]$ConfigurePi
)
function Assert-SmlNoInputDemo([int]$ExitCode, [string]$Json) {
    if ($ExitCode -ne 0) { throw 'demo_process_failed' }
    try { $document = [System.Text.Json.JsonDocument]::Parse($Json) }
    catch { throw 'demo_invalid_json' }
    try {
        $root = $document.RootElement
        $objectKind = [System.Text.Json.JsonValueKind]::Object
        if ($root.ValueKind -ne $objectKind) { throw 'demo_not_object' }
        $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
        foreach ($property in $root.EnumerateObject()) {
            if (-not $seen.Add($property.Name)) { throw 'demo_duplicate_field' }
        }
        if (-not ($seen.Contains('status') -and $seen.Contains('mode') -and $seen.Contains('input_sent'))) {
            throw 'demo_missing_fields'
        }
        $kind = [System.Text.Json.JsonValueKind]::String
        $status = $root.GetProperty('status')
        $mode = $root.GetProperty('mode')
        $sent = $root.GetProperty('input_sent')
        if ($status.ValueKind -ne $kind -or $status.GetString() -cne 'succeeded') { throw 'demo_not_succeeded' }
        if ($mode.ValueKind -ne $kind -or $mode.GetString() -cne 'simulation') { throw 'demo_not_simulation' }
        if ($sent.ValueKind -ne [System.Text.Json.JsonValueKind]::False) { throw 'demo_input_not_false' }
    } finally { $document.Dispose() }
}

function Get-SmlBootTicks($Value) {
    if ($Value -is [long] -and $Value -gt 0 -and $Value -le [DateTime]::MaxValue.Ticks) { return $Value }
    if ($Value -is [DateTimeOffset]) { return $Value.UtcTicks }
    if ($Value -is [DateTime] -and $Value.Kind -ne [DateTimeKind]::Unspecified) {
        return $Value.ToUniversalTime().Ticks
    }
    if ($Value -is [string] -and $Value -cmatch '^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,7})?(Z|[+-]\d{2}:\d{2})$') {
        $stamp = [DateTimeOffset]::MinValue
        if ([DateTimeOffset]::TryParse($Value, [Globalization.CultureInfo]::InvariantCulture,
            [Globalization.DateTimeStyles]::None, [ref]$stamp)) { return $stamp.UtcTicks }
    }
    throw 'cold_guest_invalid_boot_stamp'
}

function Assert-SmlGuestChain($Base, $Marker, [string]$BaselineHash, $Boot, $Install = $null) {
    if ($Base.phase -cne 'baseline' -or $Base.experiment -cnotmatch '^[0-9a-f]{32}$' -or
        $Marker.experiment -cne $Base.experiment -or $Marker.baseline_sha256 -cne $BaselineHash) {
        throw 'cold_guest_baseline_mismatch'
    }
    $baseTicks = Get-SmlBootTicks $Base.boot
    $nowTicks = Get-SmlBootTicks $Boot
    if ($null -eq $Install -and $baseTicks -ne $nowTicks) { throw 'cold_guest_same_boot_required' }
    if ($null -ne $Install) {
        $installTicks = Get-SmlBootTicks $Install.boot
        if ($Install.phase -cne 'install' -or $Install.experiment -cne $Base.experiment -or
            $Install.baseline_sha256 -cne $BaselineHash -or $Install.no_input_demo -isnot [bool] -or
            -not $Install.no_input_demo -or $Install.expected_runtime_sha256 -cnotmatch '^[0-9a-f]{64}$' -or
            $Install.manifest_sha256 -cnotmatch '^[0-9a-f]{64}$' -or
            $Marker.install_sha256 -cnotmatch '^[0-9a-f]{64}$' -or
            $installTicks -ne $baseTicks -or $nowTicks -le $installTicks) {
            throw 'cold_guest_install_or_reboot_mismatch'
        }
    }
}

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ($PSVersionTable.PSVersion -lt [version]'7.2') { throw 'PowerShell 7.2 or newer is required.' }
if (-not $DisposableGuest -or $env:OS -ne 'Windows_NT' -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw 'Use a disposable Windows x64 guest and explicitly pass -DisposableGuest.'
}
$local = [Environment]::GetFolderPath('LocalApplicationData')
if ([IO.Path]::GetFullPath($env:LOCALAPPDATA) -ine [IO.Path]::GetFullPath($local) -or
    $env:SAVEMYLIVER_HOME -or $env:SAVEMYLIVER_RESOURCE_ROOT -or $env:PI_CODING_AGENT_DIR) {
    throw 'Do not simulate an empty system through environment overrides.'
}
$boot = Get-SmlBootTicks (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
$program = Join-Path $local 'Programs/SaveMyLiver'
$pi = Join-Path $HOME '.pi/agent'
$installed = @(Get-ItemProperty 'HKLM:/Software/Microsoft/Windows/CurrentVersion/Uninstall/*',
    'HKLM:/Software/WOW6432Node/Microsoft/Windows/CurrentVersion/Uninstall/*',
    'HKCU:/Software/Microsoft/Windows/CurrentVersion/Uninstall/*' -ErrorAction SilentlyContinue)
$gamePattern = 'Star Rail|崩坏.星穹铁道|Zenless Zone Zero|绝区零|Arknights.Endfield|终末地|Wuthering Waves|鸣潮'
$preexisting = [ordered]@{
    product = (Test-Path $program) -or (Test-Path (Join-Path $local 'SaveMyLiver'))
    pi_config = (Test-Path (Join-Path $pi 'mcp.json')) -or (Test-Path (Join-Path $pi 'settings.json'))
    yomori = [bool]((Get-Process -Name Yomori -ErrorAction SilentlyContinue) -or
        ($installed | Where-Object DisplayName -Match '^Yomori'))
    known_games = [bool]($installed | Where-Object DisplayName -Match $gamePattern)
}
$dir = New-Item -ItemType Directory -Path $EvidenceDirectory -Force
$baseline = Join-Path $dir.FullName '01-baseline.json'
function Save-NewEvidence($path, $record) {
    $stream = [IO.File]::Open($path, 'CreateNew', 'Write', 'Read')
    try {
        $writer = [IO.StreamWriter]::new($stream, [Text.UTF8Encoding]::new($false), 4096, $true)
        try { $writer.WriteLine(($record | ConvertTo-Json -Depth 5)) } finally { $writer.Dispose() }
        $stream.Flush($true)
    } finally { $stream.Dispose() }
}
$record = [ordered]@{phase=$Phase; utc=[DateTime]::UtcNow.ToString('o'); boot=$boot; signals=$preexisting
    host_on_path=[bool](Get-Command pi -ErrorAction SilentlyContinue); claims_game_ready=$false}
if ($Phase -eq 'baseline') {
    if ($preexisting.Values -contains $true) { throw 'Detected an existing install or config; use a new guest.' }
    $record['experiment'] = [guid]::NewGuid().ToString('N')
    Save-NewEvidence $baseline $record
    $markers = Join-Path $local 'SmlColdGuestProof'
    $null = New-Item -ItemType Directory -Path $markers -Force
    $marker = Join-Path $markers ($record.experiment + '.json')
    Save-NewEvidence $marker @{experiment=$record.experiment
        baseline_sha256=(Get-FileHash -LiteralPath $baseline).Hash.ToLowerInvariant()}
    return
}
$original = Get-Content -LiteralPath $baseline -Raw | ConvertFrom-Json
if ($original.experiment -cnotmatch '^[0-9a-f]{32}$') { throw 'Invalid guest experiment.' }
$baselineHash = (Get-FileHash -LiteralPath $baseline).Hash.ToLowerInvariant()
$markerDir = Join-Path $local 'SmlColdGuestProof'
$markerPath = Join-Path $markerDir ($original.experiment + '.json')
$marker = Get-Content -LiteralPath $markerPath -Raw | ConvertFrom-Json
$record['experiment'] = $original.experiment
$record['baseline_sha256'] = $baselineHash
if ($Phase -eq 'install') {
    if ($preexisting.Values -contains $true) { throw 'Guest changed after baseline. Stop; do not overwrite.' }
    Assert-SmlGuestChain $original $marker $baselineHash $boot
    if (Test-Path -LiteralPath (Join-Path $dir.FullName '02-install.json')) { throw 'Install evidence already exists.' }
    if (-not ($Manifest -and $Bootstrap -and $OfflinePackage -and $ManifestSha256 -and $BootstrapSha256 -and $Version)) {
        throw 'Provide local release files and independently trusted bootstrap/manifest SHA-256.'
    }
    $Manifest = (Resolve-Path -LiteralPath $Manifest).Path
    $Bootstrap = (Resolve-Path -LiteralPath $Bootstrap).Path
    $OfflinePackage = (Resolve-Path -LiteralPath $OfflinePackage).Path
    if ((Get-FileHash -LiteralPath $Manifest).Hash -ine $ManifestSha256 -or
        (Get-FileHash -LiteralPath $Bootstrap).Hash -ine $BootstrapSha256) { throw 'Input trust check failed.' }
    $release = @((Get-Content -LiteralPath $Manifest -Raw | ConvertFrom-Json).releases |
        Where-Object version -CEQ $Version)
    if ($release.Count -ne 1 -or
        (Get-FileHash -LiteralPath $OfflinePackage).Hash -ine $release[0].offline_package.sha256) {
        throw 'Offline archive does not match the selected release.'
    }
    & $Bootstrap -ManifestPath $Manifest -Version $Version -Source offline -OfflinePackage $OfflinePackage -ConfigurePi:$ConfigurePi |
        Out-Null
    $record['expected_runtime_sha256'] = $release[0].bundle.sha256.ToLowerInvariant()
    $record['manifest_sha256'] = $ManifestSha256.ToLowerInvariant()
    $record['configure_pi'] = [bool]$ConfigurePi
    $output = Join-Path $dir.FullName '02-install.json'
} else {
    $installPath = Join-Path $dir.FullName '02-install.json'
    $installHash = (Get-FileHash -LiteralPath $installPath).Hash.ToLowerInvariant()
    $install = Get-Content -LiteralPath $installPath -Raw | ConvertFrom-Json
    $installedMarkerPath = Join-Path $markerDir ($original.experiment + '-install.json')
    $installedMarker = Get-Content -LiteralPath $installedMarkerPath -Raw | ConvertFrom-Json
    if ($installedMarker.experiment -cne $original.experiment -or $installedMarker.install_sha256 -cne $installHash) {
        throw 'cold_guest_install_evidence_mismatch'
    }
    $marker | Add-Member -NotePropertyName install_sha256 -NotePropertyValue $installHash
    Assert-SmlGuestChain $original $marker $baselineHash $boot $install
    $record['install_sha256'] = $installHash
    $record['expected_runtime_sha256'] = $install.expected_runtime_sha256
    $record['configure_pi'] = $install.configure_pi
    $output = Join-Path $dir.FullName '03-resume.json'
}
$current = Get-Content -LiteralPath (Join-Path $program 'current.json') -Raw | ConvertFrom-Json
if ($current.sha256 -cne $record.expected_runtime_sha256 -or $current.package -cnotmatch '^package-[0-9a-f]{16}$') {
    throw 'Installed runtime does not match the selected archive.'
}
$runtime = Join-Path $program "packages/$($current.package)/runtime/python.exe"
try {
    $PSNativeCommandUseErrorActionPreference = $false
    $lines = & $runtime -X utf8 -B -m savemyliver.commands.product demo
    $demoExit = $LASTEXITCODE
    Assert-SmlNoInputDemo $demoExit ($lines -join "`n")
} catch {
    $reason = $_.Exception.Message
    if ($reason -cnotmatch '^demo_[a-z_]+$') { $reason = 'demo_invocation_failed' }
    $failurePath = Join-Path $dir.FullName ("failure-$Phase-$([guid]::NewGuid().ToString('N')).json")
    Save-NewEvidence $failurePath @{phase=$Phase; experiment=$original.experiment; reason=$reason; boot=$boot}
    throw $reason
}
$record['no_input_demo'] = $true
if ($record.configure_pi) {
    $mcp = Get-Content -LiteralPath (Join-Path $pi 'mcp.json') -Raw | ConvertFrom-Json
    if ($mcp.mcpServers.savemyliver.command -ine $runtime) { throw 'Pi does not reference the verified runtime.' }
}
Save-NewEvidence $output $record
if ($Phase -eq 'install') {
    $installedMarkerPath = Join-Path $markerDir ($original.experiment + '-install.json')
    Save-NewEvidence $installedMarkerPath @{experiment=$original.experiment
        install_sha256=(Get-FileHash -LiteralPath $output).Hash.ToLowerInvariant()}
}
