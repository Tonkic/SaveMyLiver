"""Offline, deterministic OpenCV benchmark. No screenshots or controller calls."""
from __future__ import annotations

import argparse
import json
import platform
import time
from itertools import product

import cv2 as cv
import numpy as np


def fixture(width, height, channels, size, count):
    rng = np.random.default_rng(9070)
    shape = (height, width) if channels == 1 else (height, width, channels)
    frames = [rng.integers(0, 256, shape, dtype=np.uint8) for _ in range(3)]
    locations = [(4 + i * (size + 4), 7 + (i % 2) * (size + 4)) for i in range(count)]
    templates = []
    for x, y in locations:
        t = frames[0][y:y + size, x:x + size].copy()
        if t.shape[:2] != (size, size):
            raise ValueError('template outside fixture')
        templates.append(t)
        for frame in frames[1:]:
            frame[y:y + size, x:x + size] = t
    mask = rng.integers(0, 2, (size, size), dtype=np.uint8)
    return frames, templates, locations, mask


def peaks(frame, template, mask):
    scores = cv.matchTemplate(frame, template, cv.TM_CCOEFF_NORMED, mask=mask)
    _, best, _, (x, y) = cv.minMaxLoc(scores)
    # Same 5x5 exclusion as the production matcher. Do not download the score map.
    cv.rectangle(scores, (x - 2, y - 2), (x + 2, y + 2), -1, cv.FILLED)
    second = cv.minMaxLoc(scores)[1]
    return (x, y), best, second


def measure(images, mode, masked, samples, warmup):
    frames, templates, expected, mask = images
    if mode not in ('cpu', 'upload', 'resident'):
        raise ValueError('unknown backend')
    if not masked:
        mask = None
    if mode != 'cpu':
        if not cv.ocl.useOpenCL():
            raise RuntimeError('OpenCL unavailable')
        templates = [cv.UMat(t) for t in templates]
        mask = cv.UMat(mask) if masked else None
        if mode == 'resident':
            frames = [cv.UMat(frame) for frame in frames]
        cv.ocl.finish()
    durations = []
    worst_best, worst_second = 1., -1.
    for i in range(samples + warmup):
        frame = frames[i % len(frames)]
        start = time.perf_counter_ns()
        if mode == 'upload':
            frame = cv.UMat(frame)
        results = [peaks(frame, t, mask) for t in templates]
        if mode != 'cpu':
            cv.ocl.finish()
        elapsed = (time.perf_counter_ns() - start) / 1e6
        for pos, (actual, best, second) in zip(expected, results, strict=True):
            if actual != pos or not (0.999 <= best <= 1.001 and -1.001 <= second < 0.95):
                raise ValueError(f'wrong or ambiguous match: {pos} vs {actual}, {best}, {second}')
            worst_best = min(worst_best, best)
            worst_second = max(worst_second, second)
        if i >= warmup:
            durations.append(elapsed)
    return {'mode': mode, 'p50_p95_p99_ms': np.percentile(durations, [50, 95, 99]).round(4).tolist(),
            'min_best': worst_best, 'max_second': worst_second}


def run(samples=100, warmup=10, full=False, cpu_only=False):
    if not (1 <= warmup <= 100 and 1 <= samples <= 10000):
        raise ValueError('expected 1..100 warmups and 1..10000 samples')
    old = cv.ocl.useOpenCL()
    try:
        cv.ocl.setUseOpenCL(not cpu_only)
        enabled = cv.ocl.useOpenCL() and not cpu_only
        rows = []
        report = {'kind': 'synthetic_match_only', 'opencv': cv.__version__, 'host': platform.machine(),
                  'opencl_device': cv.ocl.Device_getDefault().name() if enabled else None,
                  'threads': cv.getNumThreads(), 'samples': samples, 'warmup': warmup, 'results': rows}
        cases = list(product([(160, 90), (320, 180), (1920, 1080)], (1, 3), (16, 32)))
        for (w, h), c, size in cases:
            for count, masked in ([(1, False), (4, False), (1, True)] if full else [(1, False)]):
                images = fixture(w, h, c, size, count)
                for mode in (['cpu', 'upload', 'resident'] if enabled else ['cpu']):
                    timing = measure(images, mode, masked, samples, warmup)
                    rows.append(dict(width=w, height=h, channels=c, template=size,
                                     batch=count, masked=masked, **timing))
        return report
    finally:
        cv.ocl.setUseOpenCL(old)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--samples', type=int, default=100)
    parser.add_argument('--warmup', type=int, default=10)
    parser.add_argument('--full', action='store_true', help='also measure batches and masks')
    parser.add_argument('--cpu-only', action='store_true')
    print(json.dumps(run(**vars(parser.parse_args())), allow_nan=False, indent=2))
