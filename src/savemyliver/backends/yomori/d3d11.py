"""A read-only D3D11 texture on the producer's adapter. No pixel mapping by default."""
from __future__ import annotations

import ctypes as ct
import sys
from contextlib import ExitStack
from threading import get_ident
from uuid import UUID

_P, _U, _I = ct.c_void_p, ct.c_uint32, ct.c_int32
_DXGI_SHARED_RESOURCE_READ = 0x80000000
_B8G8R8A8_UNORM = 87


class _AdapterDesc(ct.Structure):
    _fields_ = [('description', ct.c_wchar * 128), ('ids', _U * 4),
                ('memory', ct.c_size_t * 3), ('luid', ct.c_int64), ('flags', _U)]


class _Mapped(ct.Structure):
    _fields_ = [('data', _P), ('pitch', _U), ('depth', _U)]


def _guid(text):
    return (ct.c_byte * 16).from_buffer_copy(UUID(text).bytes_le)


def _method(obj, index, result, *args):
    # COM ABI slots include IUnknown. Keep signatures next to their SDK method names.
    address = ct.cast(obj, ct.POINTER(ct.POINTER(_P)))[0][index]
    return ct.WINFUNCTYPE(result, _P, *args)(address)


def _check(hr, operation):
    # WAIT_ABANDONED and WAIT_TIMEOUT are nonnegative, but not ownership.
    if hr != 0:
        raise RuntimeError(f'{operation} failed (0x{hr & 0xffffffff:08X})')


def _own(stack, ptr):
    if not ptr.value:
        raise RuntimeError('missing D3D11 object')
    stack.callback(_method(ptr, 2, _U), ptr)  # IUnknown::Release
    return ptr


def _query(stack, obj, iid):
    out = _P()
    _check(_method(obj, 0, _I, _P, _P)(obj, _guid(iid), ct.byref(out)), 'QueryInterface')
    return _own(stack, out)


def _device(stack, luid):
    if sys.platform != 'win32':
        raise OSError('Yomori D3D11 requires Windows')
    factory = _P()
    create = ct.WinDLL('dxgi').CreateDXGIFactory1
    create.argtypes = [_P, _P]
    _check(create(_guid('770aae78-f26f-4dba-a829-253c83d1b387'), ct.byref(factory)), 'CreateDXGIFactory1')
    with ExitStack() as factories:
        _own(factories, factory)
        enum = _method(factory, 12, _I, _U, _P)
        index = 0
        while True:
            adapter = _P()
            hr = enum(factory, index, ct.byref(adapter))
            if hr & 0xffffffff == 0x887A0002:  # DXGI_ERROR_NOT_FOUND
                raise RuntimeError('no hardware adapter matches the Yomori LUID')
            _check(hr, 'EnumAdapters1')
            index += 1
            with ExitStack() as candidate:
                _own(candidate, adapter)
                desc = _AdapterDesc()
                _check(_method(adapter, 10, _I, _P)(adapter, ct.byref(desc)), 'GetDesc1')
                if desc.luid != luid or desc.flags & 2:  # DXGI_ADAPTER_FLAG_SOFTWARE
                    continue
                make = ct.WinDLL('d3d11').D3D11CreateDevice
                make.argtypes = [_P, _U, _P, _U, _P, _U, _U, _P, _P, _P]
                dev, ctx = _P(), _P()
                levels = (_U * 2)(0xb000, 0xa100)
                _check(make(adapter, 0, None, 32, levels, 2, 7, ct.byref(dev), None, ct.byref(ctx)),
                       'D3D11CreateDevice')
                return _own(stack, dev), _own(stack, ctx)


class TextureReader:
    """One device/context and lazy staging texture for one or two serial read slots."""

    def __init__(self, luid, name, width, height):
        names = name if isinstance(name, tuple) else (name,)
        if not 1 <= len(names) <= 2 or not all(isinstance(n, str) and n for n in names) or len(set(names)) != len(names):
            raise ValueError('expected one or two distinct shared textures')
        self._slots = []
        self._texture = None
        self.size = width, height
        self._resources = ExitStack()
        self._staging = ExitStack()
        self._stage_size = None
        self._owner = None
        try:
            dev, ctx = _device(self._resources, luid)
            self._dev, self._ctx = dev, ctx
            dev1 = _query(self._resources, dev, 'a04bfb29-08ef-43d6-a49c-a9bdbdcbe686')
            open_shared = _method(dev1, 49, _I, ct.c_wchar_p, _U, _P, _P)
            iid = _guid('6f15aaf2-d208-4e89-9ab4-489535d34f9c')
            for resource in names:
                texture = _P()
                _check(open_shared(dev1, resource, _DXGI_SHARED_RESOURCE_READ, iid, ct.byref(texture)),
                       'OpenSharedResourceByName')
                _own(self._resources, texture)
                desc = (_U * 11)()  # D3D11_TEXTURE2D_DESC
                _method(texture, 10, None, _P)(texture, desc)
                if desc[:8] != [width, height, 1, 1, _B8G8R8A8_UNORM, 1, 0, 0] or desc[9]:
                    raise RuntimeError('unexpected shared texture description')
                mutex = _query(self._resources, texture, '9d8e1289-d7b3-465f-8126-250e349af85d')
                self._slots.append((texture, mutex))
            self._resources.callback(self._staging.close)
        except BaseException:
            self.close()
            raise

    def consume(self, callback, timeout_ms, *, index=0):
        if self._owner is not None or not self._slots:
            raise RuntimeError('texture busy or closed')
        if type(index) is not int or not 0 <= index < len(self._slots):
            raise ValueError('invalid texture slot')
        texture, mutex = self._slots[index]
        acquire = _method(mutex, 8, _I, ct.c_uint64, _U)
        release = _method(mutex, 9, _I, ct.c_uint64)
        _check(acquire(mutex, 1, timeout_ms), 'AcquireSync')
        self._texture = texture
        self._owner = get_ident()
        frame = BorrowedTexture(self)
        try:
            result = callback(frame)
        finally:
            frame._reader = None
            self._texture = None
            self._owner = None
            _method(self._ctx, 111, None)(self._ctx)  # Flush before returning the key
            _check(release(mutex, 0), 'ReleaseSync')
        _check(_method(self._dev, 39, _I)(self._dev), 'GetDeviceRemovedReason')
        return result

    def _read(self, x, y, w, h):
        if (not all(type(v) is int for v in (x, y, w, h)) or min(x, y) < 0 or min(w, h) < 1
                or x + w > self.size[0] or y + h > self.size[1]):
            raise ValueError('region outside shared texture')
        if self._stage_size != (w, h):
            self._staging.close()
            self._stage_size = None
            desc = (_U * 11)(w, h, 1, 1, _B8G8R8A8_UNORM, 1, 0, 3, 0, 0x20000, 0)
            stage = _P()
            _check(_method(self._dev, 5, _I, _P, _P, _P)(self._dev, desc, None, ct.byref(stage)),
                   'CreateTexture2D')
            self._stage = _own(self._staging, stage)
            self._stage_size = w, h
        box = (_U * 6)(x, y, 0, x + w, y + h, 1)
        ctx, dest = self._ctx, self._stage
        copy = _method(ctx, 46, None, _P, _U, _U, _U, _U, _P, _U, _P)
        copy(ctx, dest, 0, 0, 0, 0, self._texture, 0, box)
        mapped = _Mapped()
        _check(_method(ctx, 14, _I, _P, _U, _U, _U, _P)(ctx, dest, 0, 1, 0, ct.byref(mapped)), 'Map')
        try:
            if not mapped.data or mapped.pitch < w * 4:
                raise RuntimeError('invalid D3D11 row pitch')
            if mapped.pitch == w * 4:
                return ct.string_at(mapped.data, w * 4 * h)
            return b''.join(ct.string_at(mapped.data + i * mapped.pitch, w * 4) for i in range(h))
        finally:
            _method(ctx, 15, None, _P, _U)(ctx, dest, 0)  # Unmap

    def close(self):
        if self._owner is not None:
            raise RuntimeError('cannot close a borrowed texture')
        self._slots.clear()
        self._resources.close()


class BorrowedTexture:
    """Synchronous callback view. Do not retain native pointers after the callback."""

    def __init__(self, reader):
        self._reader = reader
        self.size = reader.size

    def _active(self):
        if self._reader is None or self._reader._owner != get_ident():
            raise RuntimeError('texture is not borrowed on this thread')
        return self._reader

    @property
    def native(self) -> tuple[int, int, int]:
        """Borrowed ID3D11Device, immediate context and read-only ID3D11Texture2D pointers."""
        reader = self._active()
        return reader._dev.value, reader._ctx.value, reader._texture.value

    def read_bgra(self, x: int, y: int, width: int, height: int) -> bytes:
        """Explicitly read just this region, tightly packed from top to bottom."""
        return self._active()._read(x, y, width, height)
