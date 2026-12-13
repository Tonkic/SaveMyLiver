"""User-operated local acceptance. Default: list only. Never persist pixels or identifiers."""
import argparse
import json
import math
import re
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack

from savemyliver.backends.yomori.frames import frame_utc_ms
from savemyliver.backends.yomori.stream import BufferedWindowStream
from savemyliver.backends.yomori.windows import Windows

CHECK = b'''__kernel void verify(read_only image2d_t img,uint start,uint stride,uint seed,__global uint* out){
 int x=get_global_id(0);uint b=convert_uint_rte(read_imagef(img,(int2)(x,0)).z*255.f);
 atomic_add(out,(x+1)*b);
}'''


def choose(rows, size):
    matches = [r for r in rows if not size or [r['width'], r['height']] == list(size)]
    if len(matches) != 1:
        raise ValueError('WINDOW_NOT_UNIQUE')
    return matches[0]


def measure(args, ref):
    barrier = threading.Barrier(2 if args.compare else 1, timeout=20)
    stop = threading.Event()

    def reader(gpu):
        try:
            with ExitStack() as stack:
                stream = stack.enter_context(BufferedWindowStream(args.channel, args.exe, args.luid,
                                            access='observe', window_ref=ref, port=args.port))
                w, h = stream.size
                length = min(320, w)
                region = ((w-length)//2, h//2, length, 1)
                if gpu:
                    from benchmarks.yomori.interop import Verify
                    from savemyliver.backends.yomori.opencl import OpenCLInterop
                    device = stack.enter_context(OpenCLInterop(stream))
                    op = Verify(stack, source=CHECK)

                    def read():
                        return device.read(op, region=region)
                else:
                    def read():
                        return stream.read(lambda f: sum(i*b for i, b in enumerate(f.read_bgra(*region)[::4], 1)) & 0xffffffff)
                read()
                barrier.wait()
                until = time.perf_counter() + args.warmup
                while time.perf_counter() < until and not stop.is_set():
                    read()
                before = stream.status()
                barrier.wait()
                start = last = time.perf_counter()
                samples, ages, gaps = {}, [], []
                bins = [0] * (args.seconds // 10)
                while last - start < args.seconds and not stop.is_set():
                    value, stamp = read()
                    now = time.perf_counter()
                    samples[stamp['sourceSeq']] = value
                    ages.append(frame_utc_ms() - stamp['capturedAtMs'])
                    gaps.append((now-last)*1000)
                    last = now
                    index = int((now-start)//10)
                    if index < len(bins):
                        bins[index] += 1
                after = stream.status()
                if not samples or after['confirmed'] - before['confirmed'] != len(samples):
                    raise RuntimeError('ACK_MISMATCH')
            return samples, {'mode': op.sharing if gpu else 'CPU', 'size': [w, h], 'frames': len(samples),
                                 'fps': round(len(samples)/(last-start), 3), 'elapsed': last-start,
                                 'age95_ms': sorted(ages)[math.ceil(len(ages)*.95)-1], 'maxGap_ms': max(gaps),
                                 'distinct': len(set(samples.values())), 'complete10s': bins,
                                 'dropped': after['dropped']-before['dropped'], 'closed': True}
        except BaseException:
            stop.set()
            barrier.abort()
            raise

    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(reader, [False, True] if args.compare else [False]))
    report = {'readers': [r for _, r in results]}
    if args.compare:
        a, b = (s for s, _ in results)
        common = a.keys() & b.keys()
        if not common or any(a[i] != b[i] for i in common):
            raise RuntimeError('SOURCE_MISMATCH')
        report.update(common=len(common), mismatches=0)
    return report


def confirm(image, point):
    import tkinter as tk

    from PIL import ImageDraw, ImageTk
    x, y = point
    ImageDraw.Draw(image).ellipse((x-6, y-6, x+6, y+6), outline='red', width=2)
    image.thumbnail((800, 480))
    root = tk.Tk()
    root.title('确认副会话真实单击？超时取消')
    photo = ImageTk.PhotoImage(image)
    tk.Label(root, image=photo).pack()
    accepted = tk.BooleanVar(value=False)
    tk.Button(root, text=f'确认单击 {x}, {y}', command=lambda: (accepted.set(True), root.quit())).pack()
    root.protocol('WM_DELETE_WINDOW', root.quit)
    root.after(4000, root.quit)
    root.mainloop()
    ok = accepted.get()
    root.destroy()
    if not ok:
        raise ValueError('CANCELLED')


def run(args):
    client = Windows(args.channel, args.exe, port=args.port)
    rows = client.list()
    if args.action == 'list':
        return [{k: row[k] for k in ('width', 'height', 'minimized', 'foreground')} for row in rows]
    ref = choose(rows, args.size)['window_ref']
    if args.action == 'measure':
        return measure(args, ref)
    if args.action in ('observe', 'control'):
        image, meta = client.screenshot(args.luid, ref=ref, access=args.action)
        return {'size': image.size, 'forInput': meta['forInput'], 'ageMs': frame_utc_ms()-meta['capturedAtMs']}
    if args.action == 'pointer':
        point = tuple(args.point)
        image, ticket = client.pick(point, ref=ref)
        confirm(image, point)
        result = client.activate('pointer', ref=ref, point=point, ticket=ticket)
    else:
        result = client.activate(args.action, ref=ref)
    return {k: result[k] for k in ('foreground', 'dispatched', 'released', 'restored')}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--channel', required=True)
    p.add_argument('--exe', required=True)
    p.add_argument('--port', type=int, default=23100)
    p.add_argument('--luid', type=int)
    p.add_argument('--size', nargs=2, type=int)
    p.add_argument('--point', nargs=2, type=int)
    p.add_argument('--action', default='list', choices=['list', 'observe', 'control', 'foreground', 'restore', 'pointer', 'measure'])
    p.add_argument('--compare', action='store_true')
    p.add_argument('--seconds', type=int, default=60)
    p.add_argument('--warmup', type=int, default=30)
    a = p.parse_args()
    if ((a.action == 'pointer') != bool(a.point) or a.compare and a.action != 'measure'
            or a.action in ('measure', 'observe', 'control') and not a.luid
            or not 1 <= a.seconds <= 1800 or not 0 <= a.warmup <= 300):
        p.error('invalid action, coordinates, adapter or duration')
    try:
        print(json.dumps(run(a)))
    except Exception as exc:  # noqa: BLE001 - redact all driver and transport errors at the CLI boundary
        code = re.search(r'\b(?:WINDOW|POINTER|FOREGROUND|PICK|RESTORE|SOURCE|ACK)_[A-Z_]+\b', str(exc))
        print(json.dumps({'error': code[0] if code else type(exc).__name__}))
        return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
