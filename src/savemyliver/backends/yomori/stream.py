"""Explicit local window_pipe_v1 reader. No input credentials or v1 fallback."""
from __future__ import annotations

import ctypes as ct
import os
import re
import struct
import time
from contextlib import ExitStack
from threading import Lock

from .d3d11 import TextureReader
from .frames import frame_utc_ms, local_frame_rpc
from .observe import extract_structured

_FRAME = struct.Struct('<Bqqq')


def _peer(handle, pid, started):
    import _winapi as win

    kernel = ct.WinDLL('kernel32')
    actual, session, local = ct.c_uint32(), ct.c_uint32(), ct.c_uint32()
    h = ct.c_void_p(handle)
    if not (kernel.GetNamedPipeServerProcessId(h, ct.byref(actual)) and actual.value == pid
            and kernel.GetNamedPipeServerSessionId(h, ct.byref(session))
            and kernel.ProcessIdToSessionId(os.getpid(), ct.byref(local)) and local.value == session.value):
        raise RuntimeError('wrong frame server or session')
    process = win.OpenProcess(0x1000, False, pid)
    try:
        times = (ct.c_uint64 * 4)()
        if not (kernel.GetProcessTimes(ct.c_void_p(process), *(ct.byref(times, i * 8) for i in range(4)))
                and times[0] and str(times[0]) == started and not times[1]):
            raise RuntimeError('frame server changed')
    finally:
        win.CloseHandle(process)


class _Pipe:
    def __init__(self, meta, stack):
        import _winapi as win

        self.handle = win.CreateFile('\\\\.\\pipe\\' + meta['pipe'], 0xc0000000, 0, 0, 3,
                                     0x40000000 | 0x00110000, 0)  # overlapped; identification only
        stack.callback(win.CloseHandle, self.handle)
        _peer(self.handle, meta['serverPid'], meta['serverStarted'])
        self.transfer(bytes.fromhex(meta['secret']))

    def transfer(self, data):
        import _winapi as win

        read = isinstance(data, int)
        size = data if read else len(data)
        result = bytearray()
        deadline = time.monotonic() + 6
        while len(result) < size:
            part = size - len(result) if read else data[len(result):]
            op, _ = (win.ReadFile if read else win.WriteFile)(self.handle, part, True)
            if win.WaitForSingleObject(op.event, max(0, int((deadline - time.monotonic()) * 1000))) != 0:
                op.cancel()
                op.GetOverlappedResult(True)
                raise TimeoutError('frame pipe timeout')
            n, error = op.GetOverlappedResult(True)
            if error or n <= 0:
                raise RuntimeError('frame pipe closed')
            result.extend(op.getbuffer() if read else part[:n])
        return bytes(result)


class BufferedWindowStream:
    """Single reader. Always use as a context manager; no native pointer may escape read()."""

    def __init__(self, channel_id: str, process_exe: str, adapter_luid: int, *, port=23100,
                 access=None, window_ref=None):
        if (not channel_id.strip() or channel_id != channel_id.strip()
                or not re.fullmatch(r'[^<>:"/\\|?*\x00-\x1f]{1,251}\.exe', process_exe, re.IGNORECASE)
                or type(adapter_luid) is not int or not -(2**63) <= adapter_luid < 2**63 or not adapter_luid
                or type(port) is not int or not 1024 <= port <= 65535):
            raise ValueError('expected exact channel, executable, signed hardware LUID and local port')
        self._rpc = local_frame_rpc()
        self._url = f'http://127.0.0.1:{port}/mcp/'
        self._window = {'channel_id': channel_id, 'process_exe': process_exe, 'adapter_luid': str(adapter_luid)}
        if access is not None or window_ref is not None:
            if access != 'observe':
                raise ValueError('buffered v2 streams require observe')
            self._window['access'] = access
            if window_ref is not None:
                if not isinstance(window_ref, str) or not re.fullmatch('[A-Za-z0-9+/]{32}', window_ref):
                    raise ValueError('invalid window reference')
                self._window['window_ref'] = window_ref
        self._gate = Lock()
        self._stack = ExitStack()
        self._state = 'new'
        self._version = self._seq = 0

    def _call(self, action, **fields):
        return extract_structured(self._rpc('yomori_frame_stream', dict(action=action, **fields), url=self._url))

    def _retire(self):
        reply = self._call('close', stream=self._id)
        if reply.get('stream') != self._id or reply.get('closed') is not True:
            raise RuntimeError('unconfirmed frame pipe close')

    def __enter__(self):
        if self._state != 'new':
            raise RuntimeError('stream already used')
        self._state = 'opening'
        try:
            meta = self._call('open', client_pid=os.getpid(), window=self._window)
            self._id = meta['stream']
            if not re.fullmatch('[0-9a-f]{32}', self._id):
                raise RuntimeError('invalid stream')
            self._stack.callback(self._retire)
            w, h = meta['width'], meta['height']
            if (meta.get('protocol') != 'window_pipe_v1' or meta.get('format') != 'd3d11'
                    or meta.get('forInput') is not False or meta.get('channelId') != self._window['channel_id']
                    or meta.get('adapterLuid') != self._window['adapter_luid']
                    or not re.fullmatch('[0-9a-f]{32}', meta['sessionGeneration'])
                    or not re.fullmatch('YomoriFrames_[0-9a-f]{32}', meta['pipe'])
                    or not re.fullmatch('[0-9A-F]{64}', meta['secret'])
                    or type(meta['serverPid']) is not int or not 0 < meta['serverPid'] <= 0x7fffffff
                    or not re.fullmatch('[1-9][0-9]{0,18}', meta['serverStarted'])
                    or not all(type(v) is int and 0 < v <= 8192 for v in (w, h)) or w*h > 16777216):
                raise RuntimeError('invalid buffered window negotiation')
            self.size = w, h
            self._pipe = _Pipe(meta, self._stack)
            names = self._pipe.transfer(64)
            if not re.fullmatch(b'[0-9a-f]{64}', names) or names[:32] == names[32:]:
                raise RuntimeError('invalid frame slots')
            resources = tuple('Local\\YomoriRead_' + suffix.decode() for suffix in (names[:32], names[32:]))
            self._reader = TextureReader(int(meta['adapterLuid']), resources, w, h)
            self._stack.callback(self._reader.close)
            self._state = 'open'
            return self
        except BaseException as error:
            self._abort(error)
            raise

    def _abort(self, error):
        self._state = 'closed'
        try:
            self._stack.close()
        except (OSError, RuntimeError, TypeError, ValueError) as cleanup:
            error.add_note(f'pipe cleanup failed: {type(cleanup).__name__}')

    def read_regions(self, regions):
        """Read up to 64 native (x, y, w, h) requests from one confirmed frame.

        Return a rectangle-to-immutable-BGRA mapping and the stamp with sourceSize.
        Only exact duplicates within this call share a readback.
        """
        if self._state != 'open':
            raise RuntimeError('stream not open')
        width, height = self.size
        unique = {}
        remaining = width * height
        for index, rect in enumerate(regions):
            if (index >= 64 or type(rect) not in (tuple, list) or len(rect) != 4
                    or not all(type(v) is int for v in rect)):
                raise ValueError('invalid region batch')
            x, y, w, h = rect
            if min(x, y) < 0 or min(w, h) < 1 or x + w > width or y + h > height:
                raise ValueError('region outside shared texture')
            key = x, y, w, h
            if key not in unique:
                remaining -= w * h
                if remaining < 0:
                    raise ValueError('region batch exceeds one frame')
                unique[key] = None
        if not unique:
            raise ValueError('empty region batch')
        pixels, stamp = self.read(lambda frame: {key: frame.read_bgra(*key) for key in unique})
        return pixels, {**stamp, 'sourceSize': self.size}

    def read(self, callback):
        if not self._gate.acquire(False):
            raise RuntimeError('stream busy')
        try:
            if self._state != 'open':
                raise RuntimeError('stream not open')
            self._pipe.transfer(b'\x01')
            ticket = self._pipe.transfer(_FRAME.size)
            index, version, seq, captured = _FRAME.unpack(ticket)
            if (index > 1 or version <= self._version or seq <= self._seq
                    or not 0 <= frame_utc_ms() - captured < 5000):
                raise RuntimeError('invalid or expired frame ticket')
            result = self._reader.consume(callback, 1000, index=index)
            self._pipe.transfer(ticket)
            if self._pipe.transfer(1) != b'\x01' or not 0 <= frame_utc_ms() - captured < 5000:
                raise RuntimeError('unconfirmed frame')
            self._version, self._seq = version, seq
            return result, {'sourceSeq': seq, 'capturedAtMs': captured, 'version': version}
        except BaseException as error:
            self._abort(error)
            raise
        finally:
            self._gate.release()

    def status(self):
        if self._state != 'open':
            raise RuntimeError('stream not open')
        value = self._call('status', stream=self._id)
        if value.get('stream') != self._id or value.get('connected') is not True:
            raise RuntimeError('stream disconnected')
        return {key: value[key] for key in ('confirmed', 'dropped')}

    def close(self):
        if not self._gate.acquire(False):
            raise RuntimeError('stream busy')
        try:
            self._state = 'closed'
            self._stack.close()
        finally:
            self._gate.release()

    def __exit__(self, *exc):
        self.close()
