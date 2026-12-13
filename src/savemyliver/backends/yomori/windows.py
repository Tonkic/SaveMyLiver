"""Explicit local window v2 requests. Never log returned references, images or tickets."""
import base64
import re
from io import BytesIO

from PIL import Image

from .frames import frame_utc_ms, local_frame_rpc
from .observe import extract_structured


def token(value):
    return isinstance(value, str) and re.fullmatch('[a-zA-Z0-9+/]{32}', value) is not None


def preview(data, meta):
    if (type(meta.get('capturedAtMs')) is not int or not 0 <= frame_utc_ms() - meta['capturedAtMs'] < 5000
            or not all(type(meta.get(k)) is int and 0 < meta[k] <= 8192 for k in ('width', 'height'))):
        raise RuntimeError('invalid capture metadata')
    with Image.open(BytesIO(base64.b64decode(data, validate=True)), formats=['PNG']) as image:
        if image.size != (meta['width'], meta['height']):
            raise RuntimeError('window dimensions changed')
        return image.convert('RGB')


class Windows:
    def __init__(self, channel, exe, *, port=23100):
        if (not channel or channel != channel.strip() or type(port) is not int or not 1024 <= port <= 65535
                or exe != exe.strip() or not re.fullmatch(r'[^<>:"/\\|?*\x00-\x1f]{1,251}\.exe', exe, re.IGNORECASE)):
            raise ValueError('expected exact channel, executable and local port')
        self.url = f'http://127.0.0.1:{port}/mcp/'
        self.rpc = local_frame_rpc()
        self.target = {'channel_id': channel, 'process_exe': exe}

    def _call(self, name, ref=None, **fields):
        if ref is not None:
            if not token(ref):
                raise ValueError('invalid window reference')
            fields['window_ref'] = ref
        return self.rpc('yomori_' + name, {**self.target, **fields}, url=self.url)

    def list(self):
        rows = extract_structured(self._call('windows_list'))['windows']
        if not isinstance(rows, list) or len(rows) > 32:
            raise RuntimeError('invalid window list')
        seen = set()
        for row in rows:
            if (not token(row.get('window_ref')) or row['window_ref'] in seen or row.get('visible') is not True
                    or any(type(row.get(k)) is not bool for k in ('minimized', 'foreground'))
                    or any(type(row.get(k)) is not int or row[k] < 0 for k in ('width', 'height'))):
                raise RuntimeError('invalid window identity')
            seen.add(row['window_ref'])
        return rows

    def screenshot(self, luid, *, ref=None, access='observe', lease=None):
        if (type(luid) is not int or not luid or not -(2**63) <= luid < 2**63
                or access not in ('observe', 'control') or lease is not None and access != 'control'):
            raise ValueError('invalid adapter or access')
        result = self._call('window_screenshot', ref, adapter_luid=str(luid), access=access,
                            **({} if lease is None else {'lease_id': lease}))
        meta = extract_structured(result)
        if (meta.get('channelId') != self.target['channel_id'] or meta.get('access') != access
                or meta.get('forInput') is not (access == 'control') or not token(meta.get('windowBinding'))
                or not re.fullmatch('[a-f0-9]{32}', meta['sessionGeneration'])
                or type(meta.get('frameSeq')) is not int or meta['frameSeq'] <= 0):
            raise RuntimeError('invalid screenshot binding')
        data, = [v['data'] for v in result['content'] if v['type'] == 'image' and v['mimeType'] == 'image/png']
        return preview(data, meta), meta

    @staticmethod
    def _point(point):
        if not isinstance(point, tuple) or len(point) != 2 or any(type(v) is not int or v < 0 for v in point):
            raise ValueError('explicit physical client coordinates required')
        return {'x': point[0], 'y': point[1]}

    def pick(self, point, *, ref=None):
        meta = extract_structured(self._call('window_pick', ref, **self._point(point)))
        if not token(meta.get('ticket')) or (meta['x'], meta['y']) != point:
            raise RuntimeError('invalid pick')
        return preview(meta['png'], meta), meta['ticket']

    def activate(self, method, *, ref=None, point=None, ticket=None):
        fields = {}
        if method == 'pointer' and token(ticket):
            fields = dict(ticket=ticket, **self._point(point))
        elif method not in ('foreground', 'restore') or point is not None or ticket is not None:
            raise ValueError('invalid activation or missing ticket')
        result = extract_structured(self._call('window_activate', ref, method=method, **fields))
        if (result.get('status') != method or result.get('requiresObservation') is not True
                or any(type(result.get(k)) is not bool for k in ('foreground', 'restored', 'released', 'dispatched'))
                or method == 'pointer' and not (result['dispatched'] and result['released'])):
            raise RuntimeError('uncertain activation; do not repeat')
        return result
