# Tests the deployed checker functions without impersonating a disposable guest.
[CmdletBinding()]
param([string]$DemoEvidencePath, [string]$CheckerPath = (Join-Path $PSScriptRoot 'check_cold_windows.ps1'))
$ErrorActionPreference = 'Stop'
$tokens = $null
$errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile(
    (Resolve-Path -LiteralPath $CheckerPath).Path, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw ($errors | Out-String) }
$functions = $ast.FindAll({param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
    $n.Name -in ('Assert-SmlNoInputDemo','Get-SmlBootTicks','Assert-SmlGuestChain')}, $false)
if ($functions.Count -ne 3) { throw 'The checker must define both validators.' }
. ([scriptblock]::Create(($functions.Extent.Text -join "`n")))
function Assert-Rejected([scriptblock]$Check, [string]$Expected) {
    try { & $Check }
    catch {
        if ($_.Exception.Message -ceq $Expected) { return }
        throw
    }
    throw "Unexpected acceptance ($Expected)"
}
$ok = '{"status":"succeeded","mode":"simulation","input_sent":false}'
Assert-SmlNoInputDemo 0 $ok
Assert-Rejected { Assert-SmlNoInputDemo 1 $ok } 'demo_process_failed'
Assert-Rejected { Assert-SmlNoInputDemo 0 '{"status":"cancelled","mode":"simulation","input_sent":false}' } 'demo_not_succeeded'
Assert-Rejected { Assert-SmlNoInputDemo 0 '{"status":"failed","mode":"simulation","input_sent":false}' } 'demo_not_succeeded'
Assert-Rejected { Assert-SmlNoInputDemo 0 '{"status":"succeeded","mode":"real","input_sent":false}' } 'demo_not_simulation'
Assert-Rejected { Assert-SmlNoInputDemo 0 '{"status":"succeeded","mode":"simulation","input_sent":"false"}' } 'demo_input_not_false'
Assert-Rejected { Assert-SmlNoInputDemo 0 '{"status":"succeeded","mode":"simulation","input_sent":true}' } 'demo_input_not_false'
Assert-Rejected { Assert-SmlNoInputDemo 0 '{"status":"succeeded","mode":"simulation"}' } 'demo_missing_fields'
Assert-Rejected { Assert-SmlNoInputDemo 0 ($ok + "`n" + $ok) } 'demo_invalid_json'
Assert-Rejected { Assert-SmlNoInputDemo 0 '{"' } 'demo_invalid_json'
Assert-Rejected { Assert-SmlNoInputDemo 0 ('['+$ok+']') } 'demo_not_object'
Assert-Rejected { Assert-SmlNoInputDemo 0 '{"status":"failed","status":"succeeded","mode":"simulation","input_sent":false}' } 'demo_duplicate_field'

$base = @{phase='baseline'; experiment='1'*32; boot='2026-12-16T01:00:00Z'}
$marker = @{experiment=$base.experiment; baseline_sha256='a'*64; install_sha256='b'*64}
$install = @{phase='install'; experiment=$base.experiment; baseline_sha256='a'*64;
    expected_runtime_sha256='c'*64; manifest_sha256='d'*64; boot=$base.boot; no_input_demo=$true}
Assert-SmlGuestChain $base $marker ('a'*64) '2026-12-16T02:00:00Z' $install
Assert-Rejected { Assert-SmlGuestChain $base $marker ('a'*64) $base.boot $install } 'cold_guest_install_or_reboot_mismatch'
Assert-Rejected { Assert-SmlGuestChain $base @{experiment='2'*32} ('a'*64) '2026-12-16T02:00:00Z' $install } 'cold_guest_baseline_mismatch'
Assert-Rejected { Assert-SmlGuestChain $base $marker ('e'*64) '2026-12-16T02:00:00Z' $install } 'cold_guest_baseline_mismatch'
$bad = $install.Clone(); $bad.phase = 'resume'
Assert-Rejected { Assert-SmlGuestChain $base $marker ('a'*64) '2026-12-16T02:00:00Z' $bad } 'cold_guest_install_or_reboot_mismatch'
$bad = $install.Clone(); $bad.expected_runtime_sha256 = 'invalid'
Assert-Rejected { Assert-SmlGuestChain $base $marker ('a'*64) '2026-12-16T02:00:00Z' $bad } 'cold_guest_install_or_reboot_mismatch'
$sample = Join-Path ([IO.Path]::GetTempPath()) ('sml-boot-proof-'+[guid]::NewGuid().ToString('N')+'.json')
try {
    $base.boot = '2026-12-16T01:00:00.1234567Z'
    $install.boot = '2026-12-16T09:00:00.1234567+08:00'
    @{base=$base;install=$install} | ConvertTo-Json | Set-Content -LiteralPath $sample -Encoding utf8
    $roundtrip = Get-Content -LiteralPath $sample -Raw | ConvertFrom-Json
    $ticks = Get-SmlBootTicks '2026-12-15T20:00:00.1234567-05:00'
    Assert-SmlGuestChain $roundtrip.base $marker ('a'*64) $ticks
    Assert-Rejected { Assert-SmlGuestChain $roundtrip.base $marker ('a'*64) $ticks $roundtrip.install } 'cold_guest_install_or_reboot_mismatch'
    Assert-Rejected { Assert-SmlGuestChain $roundtrip.base $marker ('a'*64) ($ticks-1) $roundtrip.install } 'cold_guest_install_or_reboot_mismatch'
    Assert-SmlGuestChain $roundtrip.base $marker ('a'*64) ($ticks+1) $roundtrip.install
    @{base=@{phase='baseline';experiment=$base.experiment;boot=$ticks};install=@{boot=$ticks}} |
        ConvertTo-Json | Set-Content -LiteralPath $sample -Encoding utf8
    $number = (Get-Content -LiteralPath $sample -Raw | ConvertFrom-Json).base.boot
    if ($number -isnot [long] -or $number -ne $ticks) { throw 'boot counter lost order or precision on disk' }
} finally { Remove-Item -LiteralPath $sample -ErrorAction SilentlyContinue }
'Cold-guest JSON and evidence-chain positive and negative cases passed.'
if ($DemoEvidencePath) {
    $evidence = Get-Content -LiteralPath $DemoEvidencePath -Raw | ConvertFrom-Json
    Assert-SmlNoInputDemo $evidence.good_exit $evidence.good
    Assert-Rejected { Assert-SmlNoInputDemo $evidence.cancelled_exit $evidence.cancelled } 'demo_not_succeeded'
    'Installed runtime success accepted; actual cancelled demo exited 0 and was rejected as success evidence.'
}
