"""Bind pointer input to the reviewed rectangle and the observed Yomori session."""

import hashlib
import json


def binding(meta):
    # Do not include raw window handles or connection metadata in exported evidence.
    values = {k: meta[k] for k in ("connectionGeneration", "windowId", "windowRef") if meta.get(k) is not None}
    if not values:
        return {}
    return {"binding_digest": hashlib.sha256(json.dumps(values, sort_keys=True).encode()).hexdigest()}


def check_preview(box, action, x, y, end_x, end_y):
    if action == "key":
        return
    left, top, width, height = box
    points = [(x, y)]
    if action == "drag":
        points.append((end_x, end_y))
    for px, py in points:
        if type(px) is not int or type(py) is not int:
            raise ValueError("point requires integer x and y")
        if not (left <= px < left + width and top <= py < top + height):
            raise ValueError("point outside reviewed preview; observe the intended area first")
