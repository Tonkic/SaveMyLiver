# Core product preview: build and verify a Windows x64 portable ZIP. Never publishes.
[CmdletBinding()]
param([string]$OutputDirectory = "dist/windows", [string[]]$ReviewedImagePacks = @(), [string]$LocalPets)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
if (-not $IsWindows -or [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne "X64") {
    throw "This build is supported only in PowerShell 7 on Windows x64."
}
$repo = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
# PSF release table: https://www.python.org/downloads/release/python-31411/
$pythonVersion = "3.14.11"
$pythonHash = "52b9775fe08eb7344068fb2ea161482cd78fdccbbe921603271cd60aaaec5964"
$archiveName = "python-$pythonVersion-embed-amd64.zip"
$uv = (Get-Command uv -CommandType Application -TotalCount 1).Source
$cargo = (Get-Command cargo -CommandType Application -TotalCount 1).Source
$out = [System.IO.Path]::GetFullPath($OutputDirectory)
$work = Join-Path ([System.IO.Path]::GetTempPath()) "SaveMyLiver-build-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $work -Force | Out-Null
if ($LocalPets) {
    $LocalPets = (Resolve-Path -LiteralPath $LocalPets).Path
    Write-Warning "Private two-character build only. Do not publish this archive."
}
Push-Location $repo
try {
    $root = Join-Path $work "payload"
    $runtime = Join-Path $root "runtime"
    $packages = Join-Path $runtime "Lib/site-packages"
    $archive = Join-Path $work $archiveName
    $wheelhouse = Join-Path $work "wheels"
    New-Item -ItemType Directory -Path $runtime, $packages, $out -Force | Out-Null
    Invoke-WebRequest "https://www.python.org/ftp/python/$pythonVersion/$archiveName" -OutFile $archive
    if ((Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $pythonHash) {
        throw "CPython archive SHA-256 does not match the pinned PSF artifact."
    }
    Expand-Archive -LiteralPath $archive -DestinationPath $runtime
    $pth = Join-Path $runtime "python314._pth"
    @("python314.zip", ".", "Lib/site-packages", "import site") | Set-Content -Encoding ascii -LiteralPath $pth
    $python = Join-Path $runtime "python.exe"
    & $python -X utf8 -c "import platform,struct,sys; assert sys.version.split()[0]=='$pythonVersion' and struct.calcsize('P') == 8 and platform.machine().lower() in ('amd64','x86_64')"
    & $python -X utf8 -B tools/release/check_manifest.py
    & $uv export --locked --no-dev --no-emit-project --extra vision --output-file (Join-Path $work "requirements.txt")
    & $uv pip install --require-hashes --only-binary ":all:" --python $python --target $packages -r (Join-Path $work "requirements.txt")
    & $uv build --wheel --python "3.14" --out-dir $wheelhouse
    $wheel = @(Get-ChildItem -LiteralPath $wheelhouse -File -Filter "*.whl")
    if ($wheel.Count -ne 1) { throw "Expected exactly one SaveMyLiver wheel." }
    & $uv pip install --no-deps --only-binary ":all:" --python $python --target $packages $wheel[0].FullName
    $oldRustFlags = $env:RUSTFLAGS
    try {
        # The shipped HUD lives next to (not inside) the Python runtime directory.
        $env:RUSTFLAGS = "$oldRustFlags -C target-feature=+crt-static".Trim()
        & $cargo build --locked --release --manifest-path "adapters/hud-companion/Cargo.toml" --target x86_64-pc-windows-msvc --target-dir (Join-Path $work "cargo")
    } finally {
        if ($null -eq $oldRustFlags) { Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue }
        else { $env:RUSTFLAGS = $oldRustFlags }
    }
    Copy-Item -LiteralPath (Join-Path $work "cargo/x86_64-pc-windows-msvc/release/savemyliver-hud.exe") -Destination $root
    # The manifest tool runs in the bundled interpreter; no build Python is used for assembly.
    $imageArgs = @()
    if ($LocalPets) { $imageArgs += "--local-pets", $LocalPets }
    foreach ($pack in $ReviewedImagePacks) { $imageArgs += "--reviewed-image-pack", $pack }
    & $python -X utf8 tools/release/windows_bundle.py build --source $repo --payload $root --output $out --python-version $pythonVersion @imageArgs
    $zip = @(Get-ChildItem -LiteralPath $out -File -Filter "SaveMyLiver-*-windows-x64.zip")
    if ($zip.Count -ne 1) { throw "Expected one ZIP in the output directory." }
    & "$PSScriptRoot/smoke_windows.ps1" -Archive $zip[0].FullName
} finally {
    Pop-Location
    Remove-Item -LiteralPath $work -Recurse -Force
}
