"""Optional Windows D3D11 → OpenCL handoff. No OpenCL load on ordinary CPU paths."""
from __future__ import annotations

import ctypes as ct
import sys
from contextlib import ExitStack
from threading import Lock, get_ident

from .d3d11 import _B8G8R8A8_UNORM, _I, _P, _U, _check, _method, _own
from .frames import frame_utc_ms

_SIZE = ct.c_size_t
_FLAGS = ct.c_uint64
_D3D11_DEVICE = 0x4019
_PREFERRED = 0x401B
_CONTEXT_D3D11_DEVICE = 0x401D
_CONTEXT_PLATFORM = 0x1084


class InteropError(RuntimeError):
    """No fallback: report the failing API, not resource or device handles."""


def _ok(code, operation):
    if code != 0:
        raise InteropError(f'{operation} failed ({code})')


def _function(lib, name, result, *args):
    fn = getattr(lib, name)
    fn.restype, fn.argtypes = result, args
    return fn


def _runtime():
    if sys.platform != 'win32' or ct.sizeof(_P) != 8:
        raise InteropError('D3D11/OpenCL requires 64-bit Windows')
    try:
        return ct.WinDLL('OpenCL.dll', winmode=0x800)  # LOAD_LIBRARY_SEARCH_SYSTEM32
    except OSError as exc:
        raise InteropError('OpenCL runtime unavailable') from exc


def _extensions(info, obj, key):
    length = _SIZE()
    _ok(info(obj, key, 0, None, ct.byref(length)), 'OpenCL extension size')
    if not 0 < length.value <= 1048576:
        raise InteropError('invalid OpenCL extension size')
    text = ct.create_string_buffer(length.value)
    _ok(info(obj, key, length.value, text, None), 'OpenCL extensions')
    return set(text.value.split())


def _match(lib, device):
    platforms = _function(lib, 'clGetPlatformIDs', _I, _U, _P, _P)
    lookup = _function(lib, 'clGetExtensionFunctionAddressForPlatform', _P, _P, ct.c_char_p)
    info = _function(lib, 'clGetDeviceInfo', _I, _P, _U, _SIZE, _P, _P)
    platform_info = _function(lib, 'clGetPlatformInfo', _I, _P, _U, _SIZE, _P, _P)
    count = _U()
    _ok(platforms(0, None, ct.byref(count)), 'clGetPlatformIDs')
    if not 0 < count.value <= 256:
        raise InteropError('invalid OpenCL platform count')
    ids = (_P * count.value)()
    _ok(platforms(count, ids, None), 'clGetPlatformIDs')
    matches = []
    misses = []
    for platform in ids:
        # KHR and NV share D3D11 enum values and ABI, not entry points.
        advertised = _extensions(platform_info, platform, 0x0904)
        for family, token in (('KHR', b'cl_khr_d3d11_sharing'), ('NV', b'cl_nv_d3d11_sharing')):
            if token in advertised:
                suffix = family
                break
        else:
            continue
        name = 'clGetDeviceIDsFromD3D11' + suffix
        address = lookup(platform, name.encode('ascii'))
        if not address:
            raise InteropError(f'{name} unavailable')
        query = ct.WINFUNCTYPE(_I, _P, _U, _P, _U, _U, _P, _P)(address)
        candidate, found = _P(), _U()
        code = query(platform, _D3D11_DEVICE, device, _PREFERRED, 1, ct.byref(candidate), ct.byref(found))
        if code in (-1, -1006):  # device not found / D3D11 device not on this platform
            misses.append(f'{name} ({code})')
            continue
        _ok(code, name)
        if not found.value:
            continue
        if found.value != 1 or not candidate.value:
            raise InteropError('ambiguous OpenCL adapter')
        kind, images = _FLAGS(), _U()
        for key, value in ((0x1000, kind), (0x1016, images)):
            _ok(info(candidate, key, ct.sizeof(value), ct.byref(value), None), 'clGetDeviceInfo')
        if kind.value & 4 and images.value:
            if token not in _extensions(info, candidate, 0x1030):
                raise InteropError(f'{suffix} D3D11 sharing not declared by device')
            matches.append((platform, candidate, suffix))
    if not matches and misses:
        raise InteropError('no matching D3D11 device: ' + ', '.join(misses))
    if len(matches) != 1:
        raise InteropError('expected one D3D11-compatible OpenCL image GPU')
    return matches[0]


class _Session:
    def __init__(self, device, resources):
        self.lib = lib = _runtime()
        self.platform, self.device, self.suffix = _match(lib, device)
        props = (ct.c_ssize_t * 5)(_CONTEXT_PLATFORM, self.platform, _CONTEXT_D3D11_DEVICE, device, 0)
        context = _function(lib, 'clCreateContext', _P, _P, _U, _P, _P, _P, _P)
        self.context = self.create(resources, 'Context', context, props, 1, ct.byref(self.device), None, None)
        queue = _function(lib, 'clCreateCommandQueue', _P, _P, _P, _FLAGS, _P)
        self.queue = self.create(resources, 'CommandQueue', queue, self.context, self.device, 0)
        self.finish = _function(lib, 'clFinish', _I, _P)
        self.import_image = self.extension('clCreateFromD3D11Texture2D' + self.suffix, _P, _P, _FLAGS, _P, _U, _P)
        signature = (_P, _U, _P, _U, _P, _P)
        self.acquire = self.extension('clEnqueueAcquireD3D11Objects' + self.suffix, _I, *signature)
        self.release = self.extension('clEnqueueReleaseD3D11Objects' + self.suffix, _I, *signature)

    def extension(self, name, result, *args):
        address = self.lib.clGetExtensionFunctionAddressForPlatform(self.platform, name.encode('ascii'))
        if not address:
            raise InteropError(f'{name} unavailable')
        return ct.WINFUNCTYPE(result, *args)(address)

    def create(self, stack, kind, create, *args):
        release = _function(self.lib, 'clRelease' + kind, _I, _P)
        status = _I()
        handle = _P(create(*args, ct.byref(status)))
        _ok(status.value, 'OpenCL create ' + kind)
        if not handle.value:
            raise InteropError('missing OpenCL ' + kind)
        stack.callback(lambda: _ok(release(handle), 'OpenCL release ' + kind))
        return handle

    def compute(self, image, region, size, operation):
        args = (self.queue, 1, ct.byref(image), 0, None, None)
        view = OpenCLImage(self, image, region, size)
        _ok(self.acquire(*args), 'clEnqueueAcquireD3D11Objects' + self.suffix)
        try:
            return operation(view)
        finally:
            view._active = False
            view._native = None
            try:
                _ok(self.release(*args), 'clEnqueueReleaseD3D11Objects' + self.suffix)
            finally:
                _ok(self.finish(self.queue), 'clFinish')


class OpenCLImage:
    """Synchronous read-only image2d_t. Use only the supplied in-order queue."""

    def __init__(self, session, image, region, size):
        self.region, self.source_size = region, size
        self.sharing = session.suffix
        self._owner, self._active = get_ident(), True
        self._native = (session.context.value, session.device.value, session.queue.value, image.value)

    @property
    def native(self):
        """Borrowed cl_context, cl_device_id, cl_command_queue, cl_mem. Never retain or release."""
        if not self._active or self._owner != get_ident():
            raise InteropError('OpenCL image outside callback')
        return self._native


def _rect(size, region):
    if region is None:
        region = (0, 0, *size)
    if not isinstance(region, (list, tuple)) or len(region) != 4 or not all(type(v) is int for v in region):
        raise ValueError('expected integer x, y, width, height')
    x, y, w, h = region
    if min(x, y) < 0 or min(w, h) < 1 or x + w > size[0] or y + h > size[1]:
        raise ValueError('region outside native window')
    return x, y, w, h


class OpenCLInterop:
    """One explicit pipeline per opened BufferedWindowStream, no capture or input of its own."""

    def __init__(self, stream):
        self._stream = stream
        self._resources = ExitStack()
        self._context = self._resources.enter_context(ExitStack())
        self._surface = self._resources.enter_context(ExitStack())
        self._size = tuple(stream.size)
        self._gate = Lock()
        self._thread = get_ident()
        self._closed = False
        self._session = self._shape = None

    def _owner(self, refs):
        # GetDevice returns an owned reference to the private texture's device.
        owner = _P()
        _method(self._target, 3, None, _P)(self._target, ct.byref(owner))
        return _own(refs, owner).value

    def _copy(self, frame, rect):
        if tuple(frame.size) != self._size:
            raise InteropError('window layout changed')
        device, context, texture = frame.native
        x, y, w, h = rect
        if self._shape is not None:
            with ExitStack() as refs:
                if self._owner(refs) != device:
                    raise InteropError('D3D11 device changed')
        if self._shape != (w, h):
            self._surface.close()
            desc = (_U * 11)(w, h, 1, 1, _B8G8R8A8_UNORM, 1, 0, 0, 8, 0, 0)
            target = _P()
            dev = _P(device)
            _check(_method(dev, 5, _I, _P, _P, _P)(dev, desc, None, ct.byref(target)), 'CreateTexture2D')
            self._target = _own(self._surface, target)
            self._image = None
            self._shape = w, h
        box = (_U * 6)(x, y, 0, x + w, y + h, 1)
        ctx = _P(context)
        copy = _method(ctx, 46, None, _P, _U, _U, _U, _U, _P, _U, _P)
        copy(ctx, self._target, 0, 0, 0, 0, texture, 0, box)
        # TextureReader flushes and releases the key before the pipe acknowledges.

    def read(self, operation, *, region=None):
        if get_ident() != self._thread or not self._gate.acquire(False):
            raise InteropError('wrong thread or busy pipeline')
        try:
            if self._closed:
                raise InteropError('closed pipeline')
            rect = _rect(self._size, region)
            if not callable(operation):
                raise TypeError('expected synchronous OpenCL operation')
            try:
                _, stamp = self._stream.read(lambda frame: self._copy(frame, rect))
                # No driver discovery, OpenCL import or kernel compilation under the reader key.
                if self._session is None:
                    with ExitStack() as refs:
                        self._session = _Session(self._owner(refs), self._context)
                if self._image is None:
                    self._image = self._session.create(self._surface, 'MemObject', self._session.import_image,
                                                       self._session.context, 4, self._target, 0)  # CL_MEM_READ_ONLY
                value = self._session.compute(self._image, rect, self._size, operation)
                if not 0 <= frame_utc_ms() - stamp['capturedAtMs'] < 5000:
                    raise InteropError('expired OpenCL result')
                return value, stamp
            except BaseException:
                self._closed = True
                self._resources.close()
                raise
        finally:
            self._gate.release()

    def close(self):
        if get_ident() != self._thread or not self._gate.acquire(False):
            raise InteropError('wrong thread or busy pipeline')
        try:
            self._closed = True
            self._resources.close()
        finally:
            self._gate.release()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()
