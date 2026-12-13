"""Synthetic D3D11/OpenCL verification. Never connects to a controller or captures a desktop."""
from __future__ import annotations

import argparse
import ctypes as ct
import json
import time
from contextlib import ExitStack

import numpy as np

from savemyliver.backends.yomori import d3d11 as dx
from savemyliver.backends.yomori import opencl as cl

P, U, Int32, Size = ct.c_void_p, ct.c_uint32, ct.c_int32, ct.c_size_t
_KERNEL = b'''
__kernel void verify(read_only image2d_t input_image, uint start, uint stride,
                     uint seed, __global uint *errors) {
    int2 p = (int2)(get_global_id(0), get_global_id(1));
    uint expected = (start + p.x + p.y * stride) * 2654435761u + seed;
    uint4 v = convert_uint4_rte(read_imagef(input_image, p) * 255.f);
    uint actual = v.z | (v.y << 8) | (v.x << 16) | (v.w << 24);
    if (expected != actual) atomic_inc(errors);
}
'''


class Synthetic:
    """Two preloaded BGRA inputs. No capture, IPC, upload or host reference scan in timed reads."""

    def __init__(self, stack, size, luid):
        self.size = width, height = size
        if luid is None:
            lib = ct.WinDLL('d3d11', winmode=0x800)
            make = cl._function(lib, 'D3D11CreateDevice', Int32, P, U, P, U, P, U, U, P, P, P)
            dev, ctx = P(), P()
            dx._check(make(None, 1, None, 32, None, 0, 7, ct.byref(dev), None, ct.byref(ctx)), 'hardware device')
            dx._own(stack, dev)
            dx._own(stack, ctx)
        else:
            dev, ctx = dx._device(stack, luid)
        self.dev, self.ctx, self.textures = dev, ctx, []
        self.slot = 0
        desc = (U * 11)(width, height, 1, 1, 87, 1, 0, 0, 8, 0, 0)
        data = np.arange(width * height, dtype=np.uint32) * np.uint32(2654435761)
        for seed in (0, 1):
            tex = P()
            dx._check(dx._method(dev, 5, Int32, P, P, P)(dev, desc, None, ct.byref(tex)), 'source texture')
            self.textures.append(dx._own(stack, tex))
            pixels = data + np.uint32(seed)
            dx._method(ctx, 48, None, P, U, P, P, U, U)(ctx, tex, 0, None, pixels.ctypes.data, width * 4, 0)
        dx._method(ctx, 111, None)(ctx)

    @property
    def native(self):
        return self.dev.value, self.ctx.value, self.textures[self.slot].value

    def read(self, callback):
        stamp = cl.frame_utc_ms()
        callback(self)
        dx._method(self.ctx, 111, None)(self.ctx)
        dx._check(dx._method(self.dev, 39, Int32)(self.dev), 'GetDeviceRemovedReason')
        return None, {'capturedAtMs': stamp}


class Verify:
    def __init__(self, stack, *, source=_KERNEL):
        self.source = source
        self.stack = stack
        self.kernel = None
        self.seed = 0

    def _init(self, context, device):
        lib = cl._runtime()

        def fn(name, *args, result=Int32):
            return cl._function(lib, name, result, *args)

        def own(kind, create, *args):
            status = Int32()
            handle = P(create(*args, ct.byref(status)))
            cl._ok(status.value, 'create ' + kind)
            release = fn('clRelease' + kind, P)
            self.stack.callback(lambda: cl._ok(release(handle), 'release ' + kind))
            return handle

        source = ct.c_char_p(self.source)
        program = own('Program', fn('clCreateProgramWithSource', P, U, P, P, P, result=P),
                      context, 1, ct.byref(source), None)
        build = fn('clBuildProgram', P, U, P, ct.c_char_p, P, P)
        cl._ok(build(program, 1, ct.byref(P(device)), b'-cl-std=CL1.2', None, None), 'clBuildProgram')
        self.kernel = own('Kernel', fn('clCreateKernel', P, ct.c_char_p, P, result=P), program, b'verify')
        self.errors = own('MemObject', fn('clCreateBuffer', P, cl._FLAGS, Size, P, P, result=P), context, 1, 4, None)
        self.arg = fn('clSetKernelArg', P, U, Size, P)
        self.fill = fn('clEnqueueFillBuffer', P, P, P, Size, Size, Size, U, P, P)
        self.enqueue = fn('clEnqueueNDRangeKernel', P, P, U, P, P, P, U, P, P)
        self.download = fn('clEnqueueReadBuffer', P, P, U, Size, Size, P, U, P, P)
        info = fn('clGetDeviceInfo', P, U, Size, P, P)
        self.info = []
        for key in (0x102B, 0x102D):
            value = ct.create_string_buffer(1024)
            cl._ok(info(device, key, len(value), value, None), 'device info')
            self.info.append(value.value.decode(errors='replace'))

    def __call__(self, view):
        context, device, queue, image = view.native
        if self.kernel is None:
            self.sharing = view.sharing
            self._init(context, device)
        x, y, w, h = view.region
        stride = view.source_size[0]
        args = P(image), U(x + y * stride), U(stride), U(self.seed), self.errors
        for index, value in enumerate(args):
            cl._ok(self.arg(self.kernel, index, ct.sizeof(value), ct.byref(value)), 'clSetKernelArg')
        count = U()
        cl._ok(self.fill(queue, self.errors, ct.byref(count), 4, 0, 4, 0, None, None), 'clear counter')
        cl._ok(self.enqueue(queue, self.kernel, 2, None, (Size * 2)(w, h), None, 0, None, None), 'verify')
        cl._ok(self.download(queue, self.errors, 1, 0, 4, ct.byref(count), 0, None, None), 'read counter')
        return count.value


def run(size, region=None, samples=100, warmup=10, luid=None):
    if (not all(0 < n <= 8192 for n in size) or size[0] * size[1] > 16777216
            or not 1 <= samples <= 10000 or not 1 <= warmup <= 100
            or (luid is not None and (not luid or not -(2**63) <= luid < 2**63))):
        raise ValueError('invalid fixture, LUID or sample count')
    rect = cl._rect(size, region)
    pixels = rect[2] * rect[3]
    with ExitStack() as stack:
        source = Synthetic(stack, size, luid)
        pipeline = stack.enter_context(cl.OpenCLInterop(source))
        verify = Verify(stack)
        start = time.perf_counter_ns()
        if pipeline.read(verify, region=rect)[0]:
            raise ValueError('initial pixel mismatch')
        cold = (time.perf_counter_ns() - start) / 1e6
        verify.seed = 1
        if pipeline.read(verify, region=rect)[0] != pixels:
            raise ValueError('negative control did not reject every pixel')
        durations = []
        for i in range(samples + warmup):
            verify.seed = source.slot = (i + 1) % 2
            start = time.perf_counter_ns()
            errors, _ = pipeline.read(verify, region=rect)
            elapsed = time.perf_counter_ns() - start
            if errors:
                raise ValueError(f'{errors} pixel mismatches')
            if i >= warmup:
                durations.append(elapsed / 1e6)
        return {'kind': 'synthetic_d3d11_opencl', 'device': verify.info[0], 'driver': verify.info[1],
                'sharing': verify.sharing,
                'size': size, 'region': rect, 'warmup': warmup, 'samples': samples, 'negative_control': pixels,
                'verified_pixels': pixels * samples, 'explicit_gpu_copy_bytes_per_frame': pixels * 4,
                'cpu_result_bytes_per_frame': 4, 'cold_ms': round(cold, 4),
                'p50_p95_p99_ms': np.percentile(durations, [50, 95, 99]).round(4).tolist()}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--size', type=int, nargs=2, required=True)
    parser.add_argument('--region', type=int, nargs=4)
    parser.add_argument('--luid', type=int)
    parser.add_argument('--samples', type=int, default=100)
    parser.add_argument('--warmup', type=int, default=10)
    print(json.dumps(run(**vars(parser.parse_args()))))
