# Build only from trusted sources. No publishing, Git or machine configuration changes.
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
Push-Location (Split-Path $PSScriptRoot)
$oldHome=$env:SML_HOME
$oldPacks=$env:SML_PACKS
$base=if($env:PI_SCRATCH_DIR){$env:PI_SCRATCH_DIR}else{[IO.Path]::GetTempPath()}
$tmp=Join-Path $base ('sml-package-'+[guid]::NewGuid().ToString('N'))
try {
    if ((rustc -vV | Out-String) -notmatch 'host: x86_64-pc-windows-msvc') {throw 'Requires x64 Windows MSVC Rust host'}
    cargo build --release --locked --target-dir target --quiet
    if($LASTEXITCODE){throw 'Build failed'}
    $stage=Join-Path $tmp 'SaveMyLiver'
    $env:SML_HOME=Join-Path $tmp 'isolated-home'
    $env:SML_PACKS=(Resolve-Path event_packs).Path
    $feed=Join-Path $stage 'community'
    New-Item -ItemType Directory -Path $feed | Out-Null
    $exe=Join-Path $stage 'savemyliver.exe'
    Copy-Item target\release\savemyliver.exe $exe
    foreach($file in @('README.md','INSTALL.md','LICENSE','THIRD-PARTY-ICONS.txt','docs/plugins.md','docs/agent-quickstart.md','docs/design.md','docs/evidence-memory.md','ideas/index.html','examples/replay.json','examples/reuse.json','.agents/servers/savemyliver.json')){
        $to=Join-Path $stage $file
        [IO.Directory]::CreateDirectory((Split-Path $to)) | Out-Null
        Copy-Item -LiteralPath $file -Destination $to
        if ($file.EndsWith('.md')) {
            $doc=[IO.File]::ReadAllText($to)
            $doc=$doc -replace '\[([^\]]+)\]\((\.\./src/[^)]+|docs/documentation-workflow\.md)\)', '$1 (`$2`)'
            [IO.File]::WriteAllText($to,$doc)
        }
    }
    $pi=Join-Path $stage '.pi'
    [IO.Directory]::CreateDirectory($pi) | Out-Null
    '{"mcpServers":{"savemyliver":{"command":"./savemyliver.exe","args":["mcp"],"exposure":"eager"}}}' | Set-Content -Encoding ascii -LiteralPath (Join-Path $pi 'mcp.json')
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
    $installerStage=Join-Path $tmp 'SaveMyLiver-windows-x64-installer'
    New-Item -ItemType Directory -Force -Path (Join-Path $installerStage 'tools') | Out-Null
    Copy-Item -LiteralPath $zip -Destination (Join-Path $installerStage 'SaveMyLiver-windows-x64-portable.zip')
    Copy-Item -LiteralPath 'target\release\savemyliver-setup.exe' -Destination (Join-Path $installerStage 'SaveMyLiver-Setup.exe')
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'Install-SaveMyLiver.cmd') -Destination $installerStage
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'Uninstall-SaveMyLiver.cmd') -Destination $installerStage
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'install-windows.ps1') -Destination (Join-Path $installerStage 'tools')
    $managed=@()
    $defaults=@()
    foreach($item in Get-ChildItem -LiteralPath $stage -Recurse -File){
        $relative=$item.FullName.Substring($stage.Length+1).Replace('\','/')
        if($relative -like 'event_packs/*'){$defaults += $relative}else{$managed += $relative}
    }
    $portableName=Split-Path $zip -Leaf
    $versionLine=Get-Content Cargo.toml | Where-Object {$_ -match '^version\s*=\s*"'} | Select-Object -First 1
    $version=[regex]::Match($versionLine,'"([^"]+)"').Groups[1].Value
    $manifest=[ordered]@{
        format=1
        product='SaveMyLiver'
        version=$version
        portable=$portableName
        portableSha256=(Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
        managedFiles=@($managed | Sort-Object)
        defaultFiles=@($defaults | Sort-Object)
        yomori=[ordered]@{available=$true; version='2.6.5'; source='https://github.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip'; sha256='9ddff66f2d38a7d544a40f6b5955eef31fcb406a41265ec235aa8e5842875d4d'; bundled=$false}
    }
    $manifest | ConvertTo-Json -Depth 10 | Set-Content -Encoding utf8 -LiteralPath (Join-Path $installerStage 'installer-manifest.json')
    $installerZip=Join-Path $tmp 'SaveMyLiver-windows-x64-installer.zip'
    [IO.Compression.ZipFile]::CreateFromDirectory($installerStage,$installerZip,[IO.Compression.CompressionLevel]::Optimal,$true)
    $installerOutput=Join-Path $PWD ('dist\'+(Split-Path $installerZip -Leaf))
    Copy-Item -LiteralPath $installerZip -Destination $installerOutput -Force
    $installerHash=(Get-FileHash $installerOutput -Algorithm SHA256).Hash.ToLowerInvariant()
    "$installerHash  $(Split-Path $installerOutput -Leaf)" | Set-Content -Encoding ascii -LiteralPath "$installerOutput.sha256"
    Write-Output "$installerOutput $installerHash"
    $standalone=Join-Path $tmp 'SaveMyLiver-Setup.exe'
    Copy-Item 'target\release\savemyliver-setup.exe' $standalone
    $bytes=[IO.File]::ReadAllBytes($installerZip)
    $writer=[IO.BinaryWriter]::new([IO.File]::Open($standalone,[IO.FileMode]::Append))
    try {
        $writer.Write($bytes)
        $writer.Write([long]$bytes.Length)
        $writer.Write([Security.Cryptography.SHA256]::Create().ComputeHash($bytes))
        $writer.Write([Text.Encoding]::ASCII.GetBytes('SMLZIP01'))
    } finally { $writer.Dispose() }
    $setup=Join-Path $PWD 'dist\SaveMyLiver-Setup.exe'
    Copy-Item $standalone $setup -Force
    $setupHash=(Get-FileHash $setup).Hash.ToLowerInvariant()
    "$setupHash  SaveMyLiver-Setup.exe" | Set-Content -Encoding ascii -LiteralPath "$setup.sha256"
    Write-Output "$setup $setupHash"
} finally {
    $env:SML_HOME=$oldHome
    $env:SML_PACKS=$oldPacks
    if(Test-Path -LiteralPath $tmp){Remove-Item -Recurse -Force -LiteralPath $tmp}
    Pop-Location
}
