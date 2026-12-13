"""Explicitly authorized v1 window benchmark. No desktop capture, input or retry."""
from __future__ import annotations

import argparse
import json
import re
import time

import numpy as np

from savemyliver.backends.yomori.frames import (
    GpuStream,
    WindowFrameTimeout,
    WindowStream,
    local_frame_rpc,
    supports_frame_format,
)
from savemyliver.backends.yomori.observe import DEFAULT_YOMORI_MCP_URL, extract_structured

MODES = ('borrow', 'roi', 'full', 'bgra8')
SIZE = (1920, 1080)
ROI = (800, 450, 320, 180)
ERRORS = (OSError, RuntimeError, ValueError, TypeError, LookupError, AttributeError)


def run(channel, exe, mode, samples=None, warmup=None, *, seconds=None, rpc=None):
    if seconds is not None:
        if samples is not None or warmup is not None or not 1 <= seconds <= 1800:
            raise ValueError('time mode requires 1..1800 seconds without frame counts')
    else:
        samples = 300 if samples is None else samples
        warmup = 30 if warmup is None else warmup
        if not 1 <= samples <= 120000 or not 1 <= warmup <= 1800:
            raise ValueError('invalid sample count')
    if (not channel.strip() or not re.fullmatch(r'[^<>:"/\\|?*\x00-\x1f]{1,251}\.exe', exe, re.IGNORECASE)
            or mode not in MODES):
        raise ValueError('invalid window, mode or sample count')
    send = rpc or local_frame_rpc()
    url = DEFAULT_YOMORI_MCP_URL
    stats = {'kind': 'window_v1', 'mode': mode, 'size': SIZE, 'requested': samples,
             'warmup': warmup, 'confirmed': 0, 'closed': None, 'status': 'failed', 'fps': None}
    if seconds is not None:
        stats.update(seconds=seconds, warmup_seconds=30)
    window_ns = 10_000_000_000
    counts = []
    max_gap_ns = 0
    durations = []
    spans = {}
    phase = 'status'

    def timed(name, args, *, url):
        nonlocal phase
        action = args.get('action', 'status')
        if action != 'close':
            phase = action
        if name == 'yomori_frames' and action == 'open' and (
                args.get('for_input') is not False or args.get('scope') != 'window'):
            raise ValueError('read-only windows only')
        start = time.perf_counter_ns()
        try:
            result = send(name, args, url=url)
        except ERRORS as exc:
            if action == 'close':
                stats.update(closed=False, close_error=type(exc).__name__)
            raise
        finally:
            spans[action] = (time.perf_counter_ns() - start) / 1e6
        if action == 'open':
            stats['closed'] = False
        elif action == 'close':
            ack = extract_structured(result)
            stats['closed'] = ack.get('stream') == args['stream'] and ack.get('closed') is True
            if not stats['closed']:
                stats['close_error'] = 'InvalidReceipt'
        elif action == 'acquire':
            phase = 'validate_or_consume'
        return result

    def consume(view):
        if view.size != SIZE:
            raise ValueError('unexpected native size')
        if mode == 'borrow':
            return 0
        rect = ROI if mode == 'roi' else (0, 0, *SIZE)
        pixels = view.read_bgra(*rect)
        if len(pixels) != rect[2] * rect[3] * 4:
            raise ValueError('truncated readback')
        return len(pixels)

    cpu = mode == 'bgra8'
    reader = (WindowStream(timed, url, channel, exe, SIZE, control=False) if cpu else
              GpuStream(channel, process_exe=exe, url=url, rpc=timed))
    reader.expected_size = SIZE
    first = last = None
    try:
        status = extract_structured(timed('yomori_status', {'log_lines': 0}, url=url))
        matches = [c for c in status['channels'] if c.get('id') == channel]
        if (len(matches) != 1 or matches[0].get('state') != 'Connected'
                or matches[0].get('clientMode') != 'direct_gpu'
                or matches[0].get('mcpReady') is not True or matches[0].get('agentOnline') is not True
                or status['queue'].get('isRunning') is not False
                or not supports_frame_format(status, reader.format)):
            raise RuntimeError('window benchmark preconditions failed')
        warm_end = time.perf_counter_ns() + 30_000_000_000 if seconds else None
        for i in range(360000 if seconds else warmup + samples):
            start = time.perf_counter_ns()
            warming = start < warm_end if seconds else i < warmup
            if not warming and first is None:
                first = start
            if cpu:
                image, meta = reader.read(lambda: None, 4)
                byte_count = image.nbytes
            else:
                byte_count, meta = reader.read(consume)
            end = time.perf_counter_ns()
            age = time.time_ns() // 1_000_000 - meta['capturedAtMs']
            if not 0 <= age < 5000:
                raise RuntimeError('invalid age')
            if warming:
                continue
            max_gap_ns = max(max_gap_ns, end - (first if last is None else last))
            last = end
            # A confirmation exactly on a boundary belongs to the preceding interval.
            bucket = max(0, (end - first - 1) // window_ns)
            while len(counts) <= bucket:
                counts.append(0)
            counts[bucket] += 1
            total = (end - start) / 1e6
            client = total - spans['acquire'] - spans['release']
            durations.append((total, spans['acquire'], client, spans['release'], age))
            stats.update(confirmed=len(durations), client_pixel_bytes=byte_count,
                         readback_bytes=SIZE[0] * SIZE[1] * 4 if cpu else byte_count)
            if seconds and last - first >= seconds * 1_000_000_000:
                break
        else:
            if seconds:
                raise RuntimeError('sample limit reached before requested duration')
        stats['status'] = 'ok'
    except ERRORS as exc:
        stats.update(status='failed', failed_stage=phase, error_type=type(exc).__name__,
                     timeout=isinstance(exc, (WindowFrameTimeout, TimeoutError)) or
                     any(text in str(exc) for text in ('未等到新的窗口 GPU 帧', '超时', '取帧剩余时间不足')))
    finally:
        try:
            reader.close()
        except ERRORS as exc:
            stats.update(status='failed', closed=False)
            stats.setdefault('close_error', type(exc).__name__)
        stats['open_rpc_ms'] = spans.get('open')
        stats['close_rpc_ms'] = spans.get('close')
    if durations:
        fields = ('cycle', 'acquire_rpc', 'client_including_validation', 'release_rpc', 'age')
        quantiles = np.percentile(durations, [50, 95, 99], axis=0).round(3).T.tolist()
        stats['p50_p95_p99_ms'] = dict(zip(fields, quantiles, strict=True))
        stats['max_cycle_ms'] = max(row[0] for row in durations)
        if stats['status'] == 'ok' and stats['closed'] is True and last > first:
            stats['elapsed_s'] = (last - first) / 1e9
            stats['fps'] = round(len(durations) / stats['elapsed_s'], 3)
            stats['max_gap_ms'] = max_gap_ns / 1e6
            stats['confirmed_per_10s'] = counts[:(last - first) // window_ns]
    if stats['fps'] is None:
        stats['status'] = 'failed'
    return stats


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--channel', required=True, help='verified channel ID, not a display name')
    parser.add_argument('--exe', required=True, help='approved test window executable basename')
    parser.add_argument('--mode', required=True, choices=MODES)
    length = parser.add_mutually_exclusive_group()
    length.add_argument('--samples', type=int, help='confirmed frames (default: 300)')
    length.add_argument('--seconds', type=int, help='measure 1..1800 seconds after a 30 second warmup')
    parser.add_argument('--warmup', type=int, help='warmup frames in sample mode (default: 30)')
    report = run(**vars(parser.parse_args()))
    print(json.dumps(report, allow_nan=False, indent=2))
    raise SystemExit(0 if report['status'] == 'ok' else 1)
