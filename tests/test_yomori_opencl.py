from concurrent.futures import ThreadPoolExecutor
from types import SimpleNamespace

import pytest

from savemyliver.backends.yomori import opencl as cl


@pytest.mark.parametrize('rect', [(True, 0, 1, 1), (-1, 0, 1, 1), (0, 0, 0, 2),
                                  (2, 1, 3, 2), (0, 0, 1, 4), (0, 1), 'test'])
def test_invalid_region(rect):
    with pytest.raises(ValueError):
        cl._rect((4, 3), rect)


@pytest.mark.parametrize('mode', ['missing', 'none', 'multiple', 'cpu', 'no_images', 'gpu',
                                  'nv', 'nv_none', 'mismatch', 'both', 'broken_khr', 'undeclared'])
def test_match(monkeypatch, mode):
    def platforms(n, ids, count):
        if ids is None:
            count._obj.value = 1
        else:
            ids[0] = 7
        return 0

    calls = []

    def lookup(platform, name):
        calls.append(name)
        return None if mode == 'missing' else name

    def query(platform, source, device, kind, n, result, found):
        assert device == 42
        result._obj.value = 9
        found._obj.value = 2 if mode == 'multiple' else 1
        if mode == 'broken_khr' or (mode.startswith('nv') and calls[-1].endswith(b'KHR')):
            return -59
        return -1 if mode in ('none', 'nv_none') else 0

    def info(device, key, length, value, unused):
        if key in (0x904, 0x1030):
            text = b'cl_khr_d3d11_sharing'
            if mode.startswith('nv') or (mode == 'mismatch' and key == 0x1030):
                text = b'cl_nv_d3d11_sharing'
            if mode in ('both', 'broken_khr'):
                text += b' cl_nv_d3d11_sharing'
            if mode == 'undeclared':
                text += b'_other'
            if value is None:
                unused._obj.value = len(text) + 1
            else:
                value.value = text
            return 0
        if key == 0x1000:
            value._obj.value = 2 if mode == 'cpu' else 4
        else:
            value._obj.value = int(mode != 'no_images')
        return 0

    monkeypatch.setattr(cl.ct, 'WINFUNCTYPE', lambda *a: lambda address: query, raising=False)
    lib = SimpleNamespace(clGetPlatformIDs=platforms, clGetDeviceInfo=info, clGetPlatformInfo=info,
                          clGetExtensionFunctionAddressForPlatform=lookup)
    if mode in ('gpu', 'nv', 'both'):
        assert cl._match(lib, 42)[1].value == 9
    else:
        with pytest.raises(cl.InteropError):
            cl._match(lib, 42)

    suffix = b'NV' if mode.startswith('nv') else b'KHR'
    assert calls == ([] if mode == 'undeclared' else [b'clGetDeviceIDsFromD3D11' + suffix])


@pytest.fixture
def setup(monkeypatch):
    log = []
    frame = SimpleNamespace(size=(4, 3), native=(1, 2, 3))

    def read(callback):
        callback(frame)
        if stream.fail:
            raise RuntimeError('no ack')
        log.append('ack')
        return None, {'capturedAtMs': 100}

    stream = SimpleNamespace(size=frame.size, read=read, fail=False)

    def method(obj, slot, *types):
        def invoke(*args):
            if slot == 46:
                log.append('copy')
            else:
                assert slot in (3, 5)
                args[-1]._obj.value = 1 if slot == 3 else 5
            return 0
        return invoke

    def own(stack, ptr):
        stack.callback(log.append, 'ref' if ptr.value == 1 else 'texture')
        return ptr

    class Session(cl._Session):
        suffix = 'KHR'
        import_image = None

        def __init__(self, device, stack):
            log.append('init')
            self.context, self.device, self.queue = map(cl._P, (6, 7, 8))
            stack.callback(log.append, 'context')

        def create(self, stack, *args):
            log.append('import')
            stack.callback(log.append, 'mem')
            return cl._P(9)

        def acquire(self, *args):
            log.append('acquire')
            return 0

        def release(self, *args):
            log.append('release')
            return 0

        def finish(self, queue):
            log.append('finish')
            return 0

    monkeypatch.setattr(cl, '_method', method)
    monkeypatch.setattr(cl, '_own', own)
    monkeypatch.setattr(cl, '_Session', Session)
    monkeypatch.setattr(cl, 'frame_utc_ms', lambda: 100)
    return cl.OpenCLInterop(stream), stream, frame, log


def test_ack_before_import_and_reuse(setup):
    pipe, _, _, log = setup
    with pipe:
        assert pipe.read(lambda view: view.region)[0] == (0, 0, 4, 3)
        assert log == ['copy', 'ack', 'init', 'ref', 'import', 'acquire', 'release', 'finish']
        for x in (1, 3):
            assert pipe.read(lambda view: view.region, region=[x, 2, 1, 1])[0] == (x, 2, 1, 1)
    pipe.close()
    assert log.count('init') == 1 and log.count('import') == 2
    assert [x for x in log if x in ('mem', 'texture', 'context')] == ['mem', 'texture'] * 2 + ['context']


def test_no_ack(setup):
    pipe, stream, _, log = setup
    stream.fail = True
    with pytest.raises(RuntimeError, match='no ack'):
        pipe.read(lambda image: pytest.fail())
    assert log == ['copy', 'texture']


def test_callback_lifetime(setup):
    pipe, _, _, log = setup
    views = []

    def operation(view):
        views.append(view)
        assert view.native == (6, 7, 8, 9)
        with pytest.raises(cl.InteropError, match='busy'):
            pipe.read(operation)
        with ThreadPoolExecutor(1) as pool:
            with pytest.raises(cl.InteropError):
                pool.submit(lambda: view.native).result()
            with pytest.raises(cl.InteropError):
                pool.submit(pipe.close).result()
        raise ValueError('kernel')

    with pytest.raises(ValueError, match='kernel'):
        pipe.read(operation)
    assert log[-5:] == ['release', 'finish', 'mem', 'texture', 'context']
    with pytest.raises(cl.InteropError):
        _ = views[0].native
    with pytest.raises(cl.InteropError, match='closed'):
        pipe.read(operation)


@pytest.mark.parametrize('failure', ['device', 'layout', 'future', 'expired', 'release', 'finish'])
def test_fail_closed(setup, monkeypatch, failure):
    pipe, _, frame, log = setup
    pipe.read(lambda view: 1)
    if failure == 'device':
        frame.native = (10, 2, 3)
    elif failure == 'layout':
        frame.size = (3, 3)
    elif failure in ('future', 'expired'):
        monkeypatch.setattr(cl, 'frame_utc_ms', lambda: 99 if failure == 'future' else 5100)
    else:
        monkeypatch.setattr(pipe._session, failure, lambda *a: -1)
    with pytest.raises(cl.InteropError):
        pipe.read(lambda view: 2)
    if failure == 'release':
        assert log[-4] == 'finish'
    assert log[-3:] == ['mem', 'texture', 'context']


def test_runtime_missing(setup, monkeypatch):
    pipe, _, _, log = setup
    monkeypatch.setattr(cl.sys, 'platform', 'linux')
    monkeypatch.setattr(cl, '_Session', lambda *a: cl._runtime())
    with pytest.raises(cl.InteropError, match='Windows'):
        pipe.read(lambda view: pytest.fail())
    assert log == ['copy', 'ack', 'ref', 'texture']


@pytest.mark.parametrize('suffix', ['NV', 'KHR'])
def test_session_binds_one_family(monkeypatch, suffix):
    names = []
    monkeypatch.setattr(cl, '_runtime', object)
    monkeypatch.setattr(cl, '_match', lambda lib, device: (7, cl._P(9), suffix))
    monkeypatch.setattr(cl, '_function', lambda *a: None)
    monkeypatch.setattr(cl._Session, 'create', lambda *a: cl._P(10))
    monkeypatch.setattr(cl._Session, 'extension', lambda self, name, *a: names.append(name))
    cl._Session(42, None)
    assert names == [name + suffix for name in ('clCreateFromD3D11Texture2D',
                                               'clEnqueueAcquireD3D11Objects',
                                               'clEnqueueReleaseD3D11Objects')]
