"""Offline reduction of recorded Yomori resource, presentation and diagnostic samples."""

import csv
import json
import re
from collections import Counter, defaultdict
from pathlib import Path
from statistics import fmean


def resources(rows):
    """Use raw counter time for CPU, monotonic sample time for the run duration."""
    if not rows:
        return 0, [], [], []
    duration = (rows[-1]['monotonicMs'] - rows[0]['monotonicMs']) / 1000
    identities = {}
    samples = defaultdict(list)
    engines = defaultdict(Counter)
    memory = defaultdict(list)
    alerts = {}
    for row in rows:
        pids = {p['pid']: p for p in row.get('processes', [])}
        for pid, info in pids.items():
            identities.setdefault(pid, info)
        for counter in row.get('raw', []):
            pid = counter['IDProcess']
            if pid in pids:
                samples[pid].append(counter)
        for item in row.get('gpu', []):
            engines[item['pid']][item['engine']] += item['pct']
        totals = defaultdict(Counter)
        for item in row.get('memory', []):
            match = re.match(r'pid_(\d+)_', item['Name'])
            if match:
                for field in ('DedicatedUsage', 'SharedUsage'):
                    totals[int(match[1])][field] += item.get(field, 0)
        for pid, values in totals.items():
            memory[pid].append(values)
        seen = set()
        for item in row.get('interference', []):
            key = item['pid'], item['name'], item['engine']
            alert = alerts.setdefault(key, {'pid': key[0], 'name': key[1], 'engine': key[2],
                                            'snapshots': 0, 'peak_pct': 0})
            alert['snapshots'] += int(key not in seen)
            alert['peak_pct'] = max(alert['peak_pct'], item['pct'])
            seen.add(key)

    processes, incomplete = [], []
    for pid, info in identities.items():
        series = samples[pid]
        if len(series) < 2 or len(series) != len(rows) or len({s['ElapsedTime'] for s in series}) != 1:
            incomplete.append(info)
            continue
        elapsed = series[-1]['Timestamp_Sys100NS'] - series[0]['Timestamp_Sys100NS']
        cpu = series[-1]['PercentProcessorTime'] - series[0]['PercentProcessorTime']
        if elapsed <= 0 or cpu < 0:
            incomplete.append(info)
            continue
        if info['role'].casefold() == 'wudfhost' and not info.get('rdpDriverVerified'):
            incomplete.append(info)
            continue
        proc = {**info, 'cpu_core_pct': 100 * cpu / elapsed,
                'private_commit_mib': fmean(s['PrivateBytes'] for s in series) / 2**20,
                'private_working_set_mib': fmean(s['WorkingSetPrivate'] for s in series) / 2**20,
                'gpu_engines': {k: v / len(rows) for k, v in engines[pid].items()}}
        for field, key in [('DedicatedUsage', 'dedicated_mib'), ('SharedUsage', 'shared_mib')]:
            proc[key] = fmean(m[field] for m in memory[pid]) / 2**20 if memory[pid] else None
        processes.append(proc)
    return duration, processes, incomplete, list(alerts.values())


def _rate(times):
    if len(times) < 2 or max(times) == min(times):
        return None
    return (len(times) - 1) / (max(times) - min(times))


def present_chains(path, display_available, pids):
    chains = defaultdict(list)
    displayed = defaultdict(list)
    with Path(path).open(encoding='utf-8-sig', newline='') as stream:
        for row in csv.DictReader(stream):
            pid = int(row['ProcessID'])
            if pid not in pids:
                continue
            key = pid, row['SwapChainAddress']
            time = float(row['TimeInSeconds'])
            chains[key].append(time)
            if display_available and row['Dropped'] == '0':
                try:
                    delay = float(row['msUntilDisplayed'])
                except (TypeError, ValueError):
                    continue
                displayed[key].append(time + delay / 1000)
    return [{'pid': pid, 'chain': chain, 'present_hz': _rate(times),
             'etw_display_hz': _rate(displayed[pid, chain])}
            for (pid, chain), times in chains.items()]


def diagnostics(text):
    for line in text.splitlines():
        rate = re.search(r'呈现\s*≈?\s*([\d.]+)\s*帧/秒', line)
        if rate:
            fields = {k: v.strip('[]') for k, v in re.findall(r'(\w+)=(\[[^\]]*\]|\S+)', line)}
            yield {**fields, 'preview_present_fps': rate[1]}


def export(directory, output):
    """Summarize sample eligibility; never mix failed runs into measured groups."""
    groups = defaultdict(list)
    excluded = []
    with (Path(directory) / 'runs.jsonl').open(encoding='utf-8-sig') as stream:
        for line in stream:
            if not line.strip():
                continue
            row = json.loads(line)
            if row['event'] not in ('sample', 'failed'):
                continue
            if row['event'] == 'failed' or row.get('sceneOk') is not True or row.get('backendOk') is not True:
                excluded.append(row)
            else:
                groups[row['run']].append(row)
    summary = {'groups': [{'run': run, 'samples': data} for run, data in groups.items()],
               'excluded': excluded}
    output = Path(output)
    output.mkdir(parents=True, exist_ok=True)
    (output / 'summary.json').write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding='utf-8')
