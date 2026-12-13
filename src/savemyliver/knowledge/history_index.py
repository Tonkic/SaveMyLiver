"""Bounded history index. Recheck content even on filesystems with coarse timestamps."""

import json
from functools import lru_cache

from savemyliver.knowledge.storage import MAX_JSON


def _fields(raw):
    value = json.loads(raw.decode('utf-8'))
    if not isinstance(value, dict):
        raise TypeError('expected a JSON object')
    if value.get('schema_version') != 1:
        raise ValueError('unsupported evidence schema')
    order = (value['recorded_at'], value['run_id'], value['sequence'])
    return order, value['context']['event_id']


# Do not retain large metadata, mutable caller objects, image data or live authorizations.
_index = lru_cache(maxsize=1024)(_fields)


def history_page(paths, event_id, offset, limit):
    rows = []
    for path in paths:
        with path.open('rb') as stream:
            raw = stream.read(16 * 1024)
            if len(raw) == 16 * 1024:
                raw += stream.read(MAX_JSON + 1 - len(raw))
        if len(raw) > MAX_JSON:
            raise ValueError('JSON size limit exceeded')
        order, event = _index(raw) if len(raw) <= 16 * 1024 else _fields(raw)
        if event_id is None or event == event_id:
            rows.append((order, raw))
    rows.sort(key=lambda row: row[0])
    return {'total': len(rows), 'historical_only': True,
            'records': [json.loads(raw.decode('utf-8')) for _, raw in rows[offset:offset + limit]]}
