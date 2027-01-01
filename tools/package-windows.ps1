# Build only from trusted sources. No publishing, Git or machine configuration changes.
param(
    [string]$ReleaseTag = '',
    [string]$Commit = '',
    [string]$StageDir = ''
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
Push-Location (Split-Path $PSScriptRoot)
$oldHome=$env:SML_HOME
$oldPacks=$env:SML_PACKS
$base=if($env:PI_SCRATCH_DIR){$env:PI_SCRATCH_DIR}else{[IO.Path]::GetTempPath()}
$tmp=Join-Path $base ('sml-package-'+[guid]::NewGuid().ToString('N'))

function Find-InnoSetupCompiler {
    if ($env:INNO_ISCC -and (Test-Path -LiteralPath $env:INNO_ISCC -PathType Leaf)) {
        return (Resolve-Path -LiteralPath $env:INNO_ISCC).Path
    }
    $cmd = Get-Command 'ISCC.exe' -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $candidates = @(
        'C:\Program Files (x86)\Inno Setup 6\ISCC.exe',
        'C:\Program Files\Inno Setup 6\ISCC.exe',
        (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
    )
    foreach ($regPath in @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 6_is1',
        'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 6_is1',
        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 6_is1'
    )) {
        $prop = Get-ItemProperty -LiteralPath $regPath -ErrorAction SilentlyContinue
        if ($prop -and $prop.PSObject.Properties['InstallLocation'] -and $prop.InstallLocation) {
            $candidates += (Join-Path $prop.InstallLocation 'ISCC.exe')
        }
    }
    foreach ($c in $candidates) {
        if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) {
            return (Resolve-Path -LiteralPath $c).Path
        }
    }
    throw 'Inno Setup 6 (ISCC.exe) not found. Install via: winget install --id JRSoftware.InnoSetup -e'
}

try {
    if ((rustc -vV | Out-String) -notmatch 'host: x86_64-pc-windows-msvc') {throw 'Requires x64 Windows MSVC Rust host'}
    $iscc = Find-InnoSetupCompiler
    $targetDir = 'target'
    $defaultReleaseExe = Join-Path $PWD 'target\release\savemyliver.exe'
    if (Test-Path -LiteralPath $defaultReleaseExe -PathType Leaf) {
        try {
            $lockProbe = [IO.File]::Open($defaultReleaseExe, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
            $lockProbe.Dispose()
        } catch {
            $targetDir = 'target\package-build'
            Write-Warning "target\release\savemyliver.exe is in use; building release package in $targetDir"
        }
    }
    cargo build --release --locked --bin savemyliver --target-dir $targetDir --quiet
    if($LASTEXITCODE){throw 'Build failed'}
    $stage=Join-Path $tmp 'SaveMyLiver'
    $env:SML_HOME=Join-Path $tmp 'isolated-home'
    $env:SML_PACKS=(Resolve-Path event_packs).Path
    $feed=Join-Path $stage 'community'
    New-Item -ItemType Directory -Path $feed | Out-Null
    $exe=Join-Path $stage 'savemyliver.exe'
    $releaseOutDir=Join-Path $targetDir 'release'
    Copy-Item (Join-Path $releaseOutDir 'savemyliver.exe') $exe
    $directMlDll=Join-Path $releaseOutDir 'DirectML.dll'
    if (-not (Test-Path -LiteralPath $directMlDll -PathType Leaf)) {
        throw "Expected DirectML.dll alongside savemyliver.exe in $releaseOutDir"
    }
    foreach ($dll in @(Get-ChildItem -LiteralPath $releaseOutDir -Filter '*.dll' -File -ErrorAction SilentlyContinue)) {
        if ($dll.Name -match '^(DirectML|onnxruntime.*)\.dll$') {
            Copy-Item -LiteralPath $dll.FullName -Destination (Join-Path $stage $dll.Name)
        }
    }
    foreach($file in @('README.md','INSTALL.md','LICENSE','THIRD-PARTY-ICONS.txt','docs/plugins.md','docs/agent-quickstart.md','docs/session-backends.md','docs/design.md','docs/evidence-memory.md','docs/roadmap.md','docs/assets/architecture.svg','examples/replay.json','examples/reuse.json','.agents/servers/savemyliver.json','.agents/skills/savemyliver/SKILL.md')){
        $to=Join-Path $stage $file
        [IO.Directory]::CreateDirectory((Split-Path $to)) | Out-Null
        Copy-Item -LiteralPath $file -Destination $to
        if ($file.EndsWith('.md')) {
            $doc=[IO.File]::ReadAllText($to)
            $doc=$doc -replace '\[([^\]]+)\]\((\.\./src/[^)]+|docs/(?:documentation-workflow|development)\.md)\)', '$1 (`$2`)'
            [IO.File]::WriteAllText($to,$doc)
        }
    }
    # PI-Desktop starts project servers with the opened folder as the working directory.
    $desktopFile=Join-Path $stage '.agents\servers\savemyliver.json'
    $desktop=[IO.File]::ReadAllText($desktopFile) | ConvertFrom-Json
    $desktop.args=@('/d','/c','.\savemyliver.exe','mcp')
    [IO.File]::WriteAllText($desktopFile,($desktop | ConvertTo-Json -Depth 8))
    $pi=Join-Path $stage '.pi'
    [IO.Directory]::CreateDirectory($pi) | Out-Null
    '{"mcpServers":{"savemyliver":{"command":"./savemyliver.exe","args":["mcp"],"exposure":"direct"}}}' | Set-Content -Encoding ascii -LiteralPath (Join-Path $pi 'mcp.json')
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'Install-PI.cmd') -Destination $stage
    foreach($id in @('walkthrough','reuse','tv-entry')){
        $src=Join-Path $env:SML_PACKS $id
        & $exe plugin pack $src '1.0.0' (Join-Path $feed "$id.smlpack") | Out-Null
        if($LASTEXITCODE){throw "Plugin check failed: $id"}
        $dest=Join-Path $stage "event_packs\$id"
        [IO.Directory]::CreateDirectory($dest) | Out-Null
        Copy-Item -LiteralPath (Join-Path $src 'graph.json') -Destination $dest
    }
    & $exe plugin index $feed | Out-Null
    if($LASTEXITCODE){throw 'Index check failed'}
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip=Join-Path $tmp 'SaveMyLiver-windows-x64-portable.zip'
    [IO.Compression.ZipFile]::CreateFromDirectory($stage,$zip,[IO.Compression.CompressionLevel]::Optimal,$true)
    [IO.Directory]::CreateDirectory((Join-Path $PWD 'dist')) | Out-Null
    $output=Join-Path $PWD ('dist\'+(Split-Path $zip -Leaf))
    Copy-Item -LiteralPath $zip -Destination $output -Force
    $hash=(Get-FileHash $output -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path $output -Leaf)" | Set-Content -Encoding ascii -LiteralPath "$output.sha256"
    Write-Output "$output $hash"

    $versionLine=Get-Content Cargo.toml | Where-Object {$_ -match '^version\s*=\s*"'} | Select-Object -First 1
    $version=[regex]::Match($versionLine,'"([^"]+)"').Groups[1].Value
    $displayVersion=$version
    if ($env:SML_BUILD_CHANNEL -eq 'beta') {
        if ($ReleaseTag -or $env:SML_DEV_VERSION -cnotmatch '^[0-9]+\.[0-9]+\.[0-9]+\.dev[1-9][0-9]*$') { throw 'Invalid beta package version' }
        $displayVersion=$env:SML_DEV_VERSION
    }
    if ((& $exe --version) -cne "SaveMyLiver $displayVersion (Rust)") { throw 'Binary version mismatch' }
    $issPath=Join-Path $PSScriptRoot 'installer\SaveMyLiver.iss'
    $innoOut=Join-Path $tmp 'inno-out'
    [IO.Directory]::CreateDirectory($innoOut) | Out-Null
    & $iscc /Q "/DAppVersion=$displayVersion" "/DStageDir=$stage" "/DOutputDir=$innoOut" "/DRepoRoot=$PWD" $issPath
    if($LASTEXITCODE){throw "Inno Setup compilation failed (exit $LASTEXITCODE)"}

    $builtSetup=Join-Path $innoOut 'SaveMyLiver-Setup.exe'
    $setup=Join-Path $PWD 'dist\SaveMyLiver-Setup.exe'
    Copy-Item -LiteralPath $builtSetup -Destination $setup -Force
    $setupHash=(Get-FileHash $setup -Algorithm SHA256).Hash.ToLowerInvariant()
    "$setupHash  SaveMyLiver-Setup.exe" | Set-Content -Encoding ascii -LiteralPath "$setup.sha256"
    Write-Output "$setup $setupHash"

    $installerStage=Join-Path $tmp 'SaveMyLiver-windows-x64-installer'
    [IO.Directory]::CreateDirectory($installerStage) | Out-Null
    Copy-Item -LiteralPath $setup -Destination (Join-Path $installerStage 'SaveMyLiver-Setup.exe')
    Copy-Item -LiteralPath "$setup.sha256" -Destination (Join-Path $installerStage 'SaveMyLiver-Setup.exe.sha256')
    $installerZip=Join-Path $tmp 'SaveMyLiver-windows-x64-installer.zip'
    [IO.Compression.ZipFile]::CreateFromDirectory($installerStage,$installerZip,[IO.Compression.CompressionLevel]::Optimal,$true)
    $installerOutput=Join-Path $PWD ('dist\'+(Split-Path $installerZip -Leaf))
    Copy-Item -LiteralPath $installerZip -Destination $installerOutput -Force
    $installerHash=(Get-FileHash $installerOutput -Algorithm SHA256).Hash.ToLowerInvariant()
    "$installerHash  $(Split-Path $installerOutput -Leaf)" | Set-Content -Encoding ascii -LiteralPath "$installerOutput.sha256"
    Write-Output "$installerOutput $installerHash"

    if ($ReleaseTag) {
        if ($ReleaseTag -notmatch '^v(0|[1-9][0-9]{0,5})(\.(0|[1-9][0-9]{0,5})){2}(-preview\.[1-9][0-9]{0,5})?$') {
            throw "Invalid ReleaseTag: $ReleaseTag"
        }
        $tagBase = $ReleaseTag.Substring(1).Split('-')[0]
        if ($tagBase -ne $version) {
            throw "ReleaseTag base version ($tagBase) does not match Cargo.toml version ($version)"
        }
        if (-not $Commit) {
            $Commit = (git rev-parse HEAD).Trim()
        }
        if ($Commit -notmatch '^[0-9a-f]{40}$') {
            throw "Invalid 40-char Commit SHA: $Commit"
        }
        $utf8NoBom = [Text.UTF8Encoding]::new($false)
        $releaseOut = if ($StageDir) { $StageDir } else { Join-Path $PWD 'dist\release-stage' }
        [IO.Directory]::CreateDirectory($releaseOut) | Out-Null

        $bundleName = "SaveMyLiver-$version-$($Commit.Substring(0, 12))-windows-x64-portable.zip"
        $installerName = 'SaveMyLiver-Setup.exe'
        $offlineInner = Join-Path $tmp 'offline-inner'
        [IO.Directory]::CreateDirectory($offlineInner) | Out-Null
        Copy-Item -LiteralPath $setup -Destination (Join-Path $offlineInner $installerName) -Force
        Copy-Item -LiteralPath $output -Destination (Join-Path $offlineInner $bundleName) -Force

        $setupSize = (Get-Item -LiteralPath $setup).Length
        $bundleSize = (Get-Item -LiteralPath $output).Length
        $sumsText = "$setupHash  $installerName`n$hash  $bundleName`n"
        [IO.File]::WriteAllText((Join-Path $offlineInner 'SHA256SUMS.txt'), $sumsText, $utf8NoBom)

        $installGuide = @"
SaveMyLiver $ReleaseTag (Windows x64 Rust)
==========================================

本离线包包含两份等价产物（二选一即可）：
1. $installerName ：Windows 标准安装程序（Inno Setup），支持自定义目录、桌面与开始菜单快捷方式、应用卸载管理及自动测速（Gitee / GitHub）可选安装 Yomori。
2. $bundleName ：免安装绿色便携版，解压后直接运行 savemyliver.exe。

校验方式（PowerShell）：
  Get-FileHash $installerName -Algorithm SHA256
  Get-FileHash $bundleName -Algorithm SHA256
对照 SHA256SUMS.txt 中记录的摘要一致后再运行。

使用文档见便携包内的 INSTALL.md / docs/agent-quickstart.md。
"@
        [IO.File]::WriteAllText((Join-Path $offlineInner 'INSTALL.zh-CN.txt'), $installGuide, $utf8NoBom)

        $offlineName = "SaveMyLiver-$ReleaseTag-offline-x64.zip"
        $offlineZip = Join-Path $releaseOut $offlineName
        if (Test-Path -LiteralPath $offlineZip) { Remove-Item -LiteralPath $offlineZip -Force }
        [IO.Compression.ZipFile]::CreateFromDirectory($offlineInner, $offlineZip, [IO.Compression.CompressionLevel]::Optimal, $false)
        $offlineHash = (Get-FileHash -LiteralPath $offlineZip -Algorithm SHA256).Hash.ToLowerInvariant()
        $offlineSize = (Get-Item -LiteralPath $offlineZip).Length
        [IO.File]::WriteAllText("$offlineZip.sha256", "$offlineHash  $offlineName`n", $utf8NoBom)

        $channel = if ($ReleaseTag -like '*-preview.*') { 'preview' } else { 'stable' }
        $candidate = [ordered]@{
            schema_version = 1
            releases = @(
                [ordered]@{
                    version = $ReleaseTag
                    channel = $channel
                    commit = $Commit
                    installer = [ordered]@{
                        filename = $installerName
                        size = $setupSize
                        sha256 = $setupHash
                    }
                    bundle = [ordered]@{
                        filename = $bundleName
                        size = $bundleSize
                        sha256 = $hash
                    }
                    offline_package = [ordered]@{
                        filename = $offlineName
                        size = $offlineSize
                        sha256 = $offlineHash
                    }
                }
            )
        }
        $candidateJson = ($candidate | ConvertTo-Json -Depth 10) + "`n"
        [IO.File]::WriteAllText((Join-Path $releaseOut 'windows-x64.candidate.json'), $candidateJson, $utf8NoBom)
        Write-Output "$offlineZip $offlineHash"
    }
} finally {
    $env:SML_HOME=$oldHome
    $env:SML_PACKS=$oldPacks
    if(Test-Path -LiteralPath $tmp){Remove-Item -Recurse -Force -LiteralPath $tmp}
    Pop-Location
}
