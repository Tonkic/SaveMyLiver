"""Local Yomori frame streams: GPU callbacks and OKWW window pixel mapping."""
from __future__ import annotations

import ctypes
import re
import struct
import sys
import time
import urllib.request
from contextlib import contextmanager
from functools import cache, partial
from threading import Lock
from urllib.parse import urlsplit

from savemyliver.backends.yomori.d3d11 import TextureReader
from savemyliver.backends.yomori.observe import DEFAULT_YOMORI_MCP_URL, call_mcp, extract_structured


@cache
def _filetime_clock():
    clock = ctypes.WinDLL('kernel32').GetSystemTimePreciseAsFileTime
    clock.argtypes = [ctypes.POINTER(ctypes.c_uint64)]
    clock.restype = None
    return clock


def frame_utc_ms():
    """Use precise UTC even on Windows Python versions with a coarse time_ns."""
    if sys.platform != 'win32':
        return time.time_ns() // 1_000_000
    ticks = ctypes.c_uint64()
    _filetime_clock()(ctypes.byref(ticks))
    return ticks.value // 10_000 - 11_644_473_600_000


def supports_frame_format(status, pixel_format):
    if status.get('frameProtocol') != 'direct_gpu_v1':
        return False
    mode, token = status.get('frameAccess'), status.get('tokenRequired')
    formats = status.get('frameFormats')
    # dev.24 requires Bearer; a missing access declaration never permits loopback.
    if 'frameAccess' not in status and 'frameFormats' not in status:
        return token is True
    return (isinstance(formats, list) and pixel_format in formats and
            ((mode == 'loopback' and token is False) or (mode == 'bearer' and token is True)))


class WindowFrameTimeout(RuntimeError):
    """The producer rejected acquire before delivering a frame and retired the slot."""


@cache
def _mapping_api():
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    ptr, size, dword = ctypes.c_void_p, ctypes.c_size_t, ctypes.c_uint32
    kernel.OpenFileMappingW.argtypes = [dword, ctypes.c_int, ctypes.c_wchar_p]
    kernel.OpenFileMappingW.restype = ptr
    kernel.MapViewOfFile.argtypes = [ptr, dword, dword, dword, size]
    kernel.MapViewOfFile.restype = ptr
    kernel.UnmapViewOfFile.argtypes = [ptr]
    kernel.CloseHandle.argtypes = [ptr]
    return kernel


@contextmanager
def _open_view(name, length):
    # mmap(-1, ..., tagname=...) can silently create an absent object.
    kernel = _mapping_api()
    read = 4  # FILE_MAP_READ
    handle = kernel.OpenFileMappingW(read, False, name)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        address = kernel.MapViewOfFile(handle, read, 0, 0, length)
        if not address:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            yield (ctypes.c_ubyte * length).from_address(address)
        finally:
            kernel.UnmapViewOfFile(address)
    finally:
        kernel.CloseHandle(handle)


def _copy_bgr(view, width, height, seq):
    import numpy as np

    length = width * height * 4 + 16
    if len(view) != length or struct.unpack_from('<q', view)[0] != seq:
        raise RuntimeError('Yomori frame slot is incomplete')
    bgra = np.ndarray((height, width, 4), dtype=np.uint8, buffer=view, offset=8)
    bgr = bgra[:, :, :3].copy()
    if struct.unpack_from('<q', view, length - 8)[0] != seq or struct.unpack_from('<q', view)[0] != seq:
        raise RuntimeError('Yomori frame slot changed during read')
    return bgr


class _FrameStream:
    format: str

    def __init__(self, rpc, url, channel, exe, size, *, control, access=None, adapter_luid=None, window_ref=None):
        endpoint = urlsplit(url)
        if (endpoint.scheme != 'http' or endpoint.hostname not in {'127.0.0.1', 'localhost', '::1'}
                or endpoint.username is not None or endpoint.query or endpoint.fragment):
            raise ValueError('shared frames require the local Yomori endpoint')
        self.rpc, self.url, self.channel = rpc, url, channel
        self.exe, self.control = exe, control
        self.scope = 'channel' if exe is None else 'window'
        self.expected_size = size
        self.binding = None
        self.stream = self.resource = None
        self.last = 0
        self.selector = None
        if any(v is not None for v in (access, adapter_luid, window_ref)):
            if (not exe or access != ('control' if control else 'observe') or type(adapter_luid) is not int
                    or not adapter_luid or not -(2**63) <= adapter_luid < 2**63):
                raise ValueError('invalid window access or adapter')
            self.selector = {'channel_id': channel, 'process_exe': exe, 'adapter_luid': str(adapter_luid),
                             'access': access, 'format': self.format}
            if window_ref is not None:
                if not isinstance(window_ref, str) or not re.fullmatch('[A-Za-z0-9+/]{32}', window_ref):
                    raise ValueError('invalid window reference')
                self.selector['window_ref'] = window_ref

    def _call(self, action, **args):
        return extract_structured(self.rpc('yomori_frames', {'action': action, **args}, url=self.url))

    def _open(self):
        target = {} if self.exe is None else {'process_exe': self.exe}
        if self.selector is not None:
            meta = extract_structured(self.rpc('yomori_window_frames_open', self.selector, url=self.url))
        else:
            meta = self._call('open', channel_id=self.channel, scope=self.scope,
                              format=self.format, for_input=self.control, **target)
        stream = meta.get('stream')
        if not isinstance(stream, str) or not re.fullmatch('[0-9a-f]{32}', stream):
            raise RuntimeError('invalid Yomori stream ID')
        self.stream = stream
        self.generation = meta.get('sessionGeneration')
        self.luid = meta.get('adapterLuid')
        self.width, self.height = meta.get('width'), meta.get('height')
        if (not isinstance(self.generation, str) or not re.fullmatch('[0-9a-f]{32}', self.generation)
                or not isinstance(self.luid, str) or not re.fullmatch('-?[1-9][0-9]{0,18}', self.luid)
                or not -(2**63) <= int(self.luid) < 2**63 or meta.get('channelId') != self.channel
                or (self.selector is not None and self.luid != self.selector['adapter_luid'])
                or meta.get('scope') != self.scope or meta.get('format') != self.format
                or meta.get('forInput') is not self.control
                or not all(type(n) is int and 0 < n <= 8192 for n in (self.width, self.height))
                or self.width * self.height > 16777216
                or (self.expected_size is not None and (self.width, self.height) != self.expected_size)):
            raise RuntimeError('invalid Yomori frame negotiation')

    def _read(self, permit, timeout, consume):
        if self.stream is None:
            self._open()
        permit()
        # A replacement slot starts with after_seq=0, but must beat the old source clock.
        after = self.last if self.resource is not None else 0
        try:
            frame = self._call('acquire', stream=self.stream, after_seq=after,
                               timeout_ms=max(1, min(5000, int(1000 * (5 if timeout is None else timeout)))))
        except RuntimeError as exc:
            # Both failures happen before WGC copies a frame. Never accept a future
            # timestamp: discard the slot and let OKWW request a new observation.
            prefix = 'MCP rejected yomori_frames: 显存取帧失败，请核对代理版本和窗口：'
            reason = str(exc).removeprefix(prefix)
            lead = re.fullmatch(r'WGC 取帧剩余时间不足：领先 ([1-9][0-9]{0,5}) × 100 ns', reason)
            if self.format == 'bgra8' and str(exc).startswith(prefix) and (
                    reason == '未等到新的窗口 GPU 帧' or (lead and int(lead[1]) <= 500_000)):
                raise WindowFrameTimeout(str(exc)) from exc
            raise
        seq, stamp = frame.get('sourceSeq'), frame.get('capturedAtMs')
        name = frame.get('resource')
        identity = {'stream': self.stream, 'channelId': self.channel, 'sessionGeneration': self.generation,
                    'sourceSeq': seq, 'capturedAtMs': stamp}
        layout = ({'stride': self.width * 4, 'length': self.width * self.height * 4 + 16}
                  if self.format == 'bgra8' else {'stride': 0, 'length': 0, 'acquireKey': 1, 'releaseKey': 0})
        expected = {**identity, 'width': self.width, 'height': self.height, 'format': self.format,
                    'slotGeneration': self.stream, 'adapterLuid': self.luid, **layout}
        if (any(type(frame.get(k)) is not type(v) or frame[k] != v for k, v in expected.items())
                or type(seq) is not int or not self.last < seq < 2**63
                or type(stamp) is not int or not 0 <= frame_utc_ms() - stamp < 5000
                or not isinstance(name, str) or not re.fullmatch(r'Local\\YomoriRead_[0-9a-f]{32}', name)
                or self.resource not in (None, name)):
            raise RuntimeError('invalid or stale Yomori shared frame')
        self.resource = name
        result = consume(name, seq)
        permit()
        released = self._call('release', stream=self.stream, source_seq=seq)
        binding = released.get('windowBinding')
        if (any(type(released.get(k)) is not type(v) or released[k] != v for k, v in identity.items())
                or (self.scope == 'window' and (not isinstance(binding, str) or not binding))
                or (self.scope == 'channel' and binding is not None)
                or self.binding not in (None, binding)
                or type(released.get('frameSeq')) is not int or released['frameSeq'] <= 0
                or (not self.control and released['frameSeq'] != seq)
                or not 0 <= frame_utc_ms() - stamp < 5000):
            raise RuntimeError('Yomori returned a different or stale frame on release')
        self.last, self.binding = seq, binding
        return result, {**released, 'width': self.width, 'height': self.height}

    def close(self):
        if self.stream is not None:
            stream, self.stream = self.stream, None
            result = self._call('close', stream=stream)
            if result.get('stream') != stream or result.get('closed') is not True:
                raise RuntimeError('Yomori stream closure not confirmed')


class WindowStream(_FrameStream):
    format = 'bgra8'

    def reopen(self, permit):
        previous, generation, luid = self.stream, self.generation, self.luid
        self.close()
        permit()
        self._open()
        if self.stream == previous or self.generation != generation or self.luid != luid:
            raise RuntimeError('Yomori stream replacement changed connection or adapter, or reused a slot')
        self.resource = None  # Keep binding and last source sequence pinned across slots.

    def read(self, permit, timeout):
        def copy(name, seq):
            with _open_view(name, self.width * self.height * 4 + 16) as view:
                return _copy_bgr(view, self.width, self.height, seq)

        return self._read(permit, timeout, copy)


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def local_frame_rpc():
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirect())
    return partial(call_mcp, _opener=opener)


class GpuStream(_FrameStream):
    """Read-only D3D11 stream. Use as a context manager; never grants input."""

    format = 'd3d11'

    def __init__(self, channel_id: str, *, process_exe: str | None = None,
                 url: str = DEFAULT_YOMORI_MCP_URL, rpc=None, access=None, adapter_luid=None, window_ref=None):
        if not channel_id.strip() or (process_exe is not None and
                not re.fullmatch(r'[^<>:"/\\|?*\x00-\x1f]{1,251}\.exe', process_exe, re.IGNORECASE)):
            raise ValueError('expected an exact channel ID and optional executable basename')
        if rpc is None:
            rpc = local_frame_rpc()
        super().__init__(rpc, url, channel_id, process_exe, None, control=False, access=access,
                         adapter_luid=adapter_luid, window_ref=window_ref)
        self._gate = Lock()
        self._reader = None
        self._closed = False

    def _open(self):
        status = extract_structured(self.rpc('yomori_status', {'log_lines': 0}, url=self.url))
        if not supports_frame_format(status, self.format):
            raise RuntimeError('controller does not advertise usable D3D11 frames; check version and access')
        super()._open()

    def read(self, callback, *, timeout_ms: int = 4000):
        """Return (callback result, confirmed metadata); timeout_ms bounds the acquire request."""
        if type(timeout_ms) is not int or not 1 <= timeout_ms <= 5000 or not callable(callback):
            raise ValueError('expected a synchronous callback and timeout_ms in 1..5000')
        if not self._gate.acquire(False):
            raise RuntimeError('GPU stream busy')
        try:
            if self._closed:
                raise RuntimeError('GPU stream closed')

            def consume(name, seq):
                if self._reader is None:
                    self._reader = TextureReader(int(self.luid), name, self.width, self.height)
                return self._reader.consume(callback, min(timeout_ms, 1000))

            return self._read(lambda: None, timeout_ms / 1000, consume)
        except BaseException as exc:
            try:
                self._dispose()
            except (OSError, RuntimeError, TypeError, ValueError) as cleanup:
                exc.add_note(f'GPU stream cleanup failed: {type(cleanup).__name__}')
            raise
        finally:
            self._gate.release()

    def _dispose(self):
        self._closed = True
        try:
            if self._reader is not None:
                self._reader.close()
                self._reader = None
        finally:
            super().close()

    def close(self):
        if not self._gate.acquire(False):
            raise RuntimeError('GPU stream busy')
        try:
            self._dispose()
        finally:
            self._gate.release()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()
