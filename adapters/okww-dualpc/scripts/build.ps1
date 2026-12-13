param([switch]$Baseline, [int]$Jobs = 3, [string]$VS = "$env:ProgramFiles\Microsoft Visual Studio\18\Community")
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..\..").Path
$out = "$root\runs\builds\okww-yomori"
$sdk = "$out\sdk"
$official = "$root\third_party\OKWW-DualPC-beta175"
$source = "$root\third_party\OKWW-DualPC-upstream"
$build = "$out\baseline"
$targets = @('OKWWNativeDev')
$python = "$root\.venv\Scripts\python.exe"
$compare = @('input_contract_tests','garden_contract_tests','daily_contract_tests')
if (!(Test-Path $python)) { $python = 'python' }
if (!$Baseline) {
    & $python "$PSScriptRoot\stage.py"
    if ($LASTEXITCODE) { throw 'Staging rejected' }
    $source = "$out\source"
    $build = "$out\build"
    $targets += @('yomori_tests','common_preview_contract_tests')
}
$targets += $compare
foreach ($pair in @(@('bin\Qt6Core.dll','Qt6Core.dll'), @('opencv\build\x64\vc16\bin\opencv_world4120.dll','opencv_world4120.dll'), @('ov\openvino\libs\openvino.dll','openvino.dll'))) {
    if ((Get-FileHash "$sdk\$($pair[0])").Hash -ne (Get-FileHash "$official\$($pair[1])").Hash) { throw "DLL mismatch: $($pair[1])" }
}
Push-Location $source
try {
    if (Test-Path .\.venv\Scripts\python.exe) { $python = '.\.venv\Scripts\python.exe' }
    & $python tools_release\check_architecture_boundaries.py
    if ($LASTEXITCODE) { throw 'Architecture' }
    & $python tools_release\check_architecture_boundaries.py --self-test
    if ($LASTEXITCODE) { throw 'Architecture self test' }
    & $python tools_release\audit_win7.py --check-optional-apis
    if ($LASTEXITCODE) { throw 'Optional APIs' }
    $vars = cmd.exe /d /c "call `"$VS\Common7\Tools\VsDevCmd.bat`" -arch=x64 -host_arch=x64 >nul && set"
    if ($LASTEXITCODE) { throw 'MSVC initialization failed' }
    foreach ($line in $vars) { if ($line -match '^([^=]+)=(.*)$') { [Environment]::SetEnvironmentVariable($matches[1],$matches[2],'Process') } }
    $env:VSLANG='1033'
    cmake -S native -B $build -G Ninja -DCMAKE_BUILD_TYPE=Release "-DCMAKE_PREFIX_PATH=$sdk" "-DOpenCV_DIR=$sdk\opencv\build\x64\vc16\lib" "-DOpenVINO_DIR=$sdk\ov\openvino\cmake" -DOKWW_FULL_NATIVE=ON -DOKWW_BUILD_COMPAT=OFF -DOKWW_BUILD_PERSONAL=OFF
    if ($LASTEXITCODE) { throw 'CMake configuration failed' }
    cmake --build $build --target @targets -j $Jobs
    if ($LASTEXITCODE) { throw 'Build failed' }
    $env:Path = "$official;$sdk\bin;$env:Path"
    foreach ($target in $targets[1..($targets.Length-1)]) {
        $report = "$build\$target.txt"
        & "$build\$target.exe" -o "$report,txt"
        $rc = $LASTEXITCODE
        $summary = (Select-String -Path $report -Pattern '^Totals:' -Encoding UTF8).Line
        if (!$summary) { throw "Incomplete: $target ($rc)" }
        Write-Host "$target $summary"
        if ($rc -or $summary -notmatch ', 0 failed,') {
            if ($target -notin $compare -or $rc -lt 1) { throw "Failed: $target" }
            if (!$Baseline) {
                $pattern = '^FAIL!|^   Actual|^   Expected|^PASS   :|^SKIP   :'
                $reference = (Select-String -Path "$out\baseline\$target.txt" -Pattern $pattern -Encoding UTF8).Line
                $trial = (Select-String -Path $report -Pattern $pattern -Encoding UTF8).Line
                if (!$reference -or ($reference -join "`n") -cne ($trial -join "`n")) { throw "Regression: $target" }
            }
            Write-Warning "Upstream contract failures: $target. Not accepted for unattended tasks."
        }
    }
} finally { Pop-Location }
