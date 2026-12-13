import csv
import json
import runpy
from pathlib import Path

BENCH = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'benchmarks' / 'yomori' / 'summarize.py'))


def test_resource_deltas_and_interference():
    rows = []
    identities = [(1, 'controller', False), (2, 'wudfhost', True), (3, 'wudfhost', False)]
    for i in range(3):
        rows.append({
            'monotonicMs': i * 2100,
            'processes': [{'pid': p, 'role': role, 'rdpDriverVerified': verified}
                          for p, role, verified in identities],
            'raw': [{'IDProcess': p, 'ElapsedTime': p + (10 if p == 3 and i == 2 else 0),
                     'Timestamp_Sys100NS': 100 + i * 20_000_000,
                     'PercentProcessorTime': i * 2_000_000, 'WorkingSetPrivate': 2**20,
                     'PrivateBytes': 2**21} for p, _, _ in identities],
            'gpu': [{'pid': 2, 'engine': 'luid_0x12_engtype_VideoEncode', 'pct': 3}] if i == 0 else [],
            'memory': [{'Name': 'pid_2_luid_0x12', 'DedicatedUsage': 2**20, 'SharedUsage': 2**21}],
            'interference': [{'pid': 11, 'name': 'HYPHelper', 'engine': 'engtype_VideoDecode',
                              'pct': 6}] if i < 2 else [],
        })
    seconds, proc, incomplete, alerts = BENCH['resources'](rows)
    assert seconds == 4.2
    assert [(p['pid'], p['cpu_core_pct'], p['private_commit_mib']) for p in proc] == [(1, 10, 2), (2, 10, 2)]
    assert proc[1]['gpu_engines'] == {'luid_0x12_engtype_VideoEncode': 1}
    assert proc[1]['dedicated_mib'] == 1
    assert [p['pid'] for p in incomplete] == [3]
    assert [(p['pid'], p['snapshots'], p['peak_pct']) for p in alerts] == [(11, 2, 6)]


def test_etw_preview_rates_are_per_chain(tmp_path):
    path = tmp_path / 'present.csv'
    with path.open('w', newline='') as fh:
        writer = csv.writer(fh)
        writer.writerow(('ProcessID', 'SwapChainAddress', 'TimeInSeconds', 'Dropped', 'msUntilDisplayed'))
        writer.writerows((2, chain, t, 0, 5) for chain, step in [('a', 1), ('b', 2)] for t in range(0, 6, step))
    assert [p['present_hz'] for p in BENCH['present_chains'](path, True, {2})] == [1, 0.5]
    assert all(p['etw_display_hz'] is None for p in BENCH['present_chains'](path, False, {2}))


def test_excludes_invalid_scene_and_backend(tmp_path):
    (tmp_path / 'runs.jsonl').write_text('\n'.join(json.dumps(row) for row in [
        {'event': 'sample', 'run': 'wrong-scene', 'sceneOk': False, 'backendOk': True},
        {'event': 'sample', 'run': 'no-preview', 'sceneOk': True, 'backendOk': False},
        {'event': 'failed', 'run': 'blocked', 'reason': 'no viewer'},
    ]), encoding='utf-8')
    output = tmp_path / 'report'
    BENCH['export'](tmp_path, output)
    summary = json.loads((output / 'summary.json').read_text(encoding='utf-8'))
    assert summary['groups'] == []
    assert {r['run'] for r in summary['excluded']} == {'wrong-scene', 'no-preview', 'blocked'}


def test_diagnostics_preserve_zero_and_gauge_values():
    line = ('[04:10:00] [embed] 呈现 ≈32.0 帧/秒 decoder=[d3d11va] decode_codec=9 hw_init=1 '
            'hw_frames=31 sw_frames=0 decode_fail=0 endpaint n=32 codec_counts_by_id=[0,9,0] sent_acks=30 held_q=1')
    d, = BENCH['diagnostics'](line)
    assert d['decoder'] == 'd3d11va'
    assert d['preview_present_fps'] == '32.0'
    assert d['sw_frames'] == '0'
    assert d['codec_counts_by_id'] == '0,9,0'
    assert d['held_q'] == '1'
