"""Inspect OKWW party HUD matches on one Yomori channel frame or native PNG."""

from __future__ import annotations

import argparse
import io
import json
import subprocess
import sys
import time
from contextlib import redirect_stdout
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT / 'third_party/OKWW-DualPC-beta175/workshop-engine'
SIZE = (1920, 1080)
MAX_AGE_MS = 5000
PARTY_LABELS = ('char_1_text', 'char_2_text', 'char_3_text')


def capture_live(channel_id: str, url: str):
    from savemyliver.backends.yomori.observe import call_mcp, extract_structured, observe_channel

    if not channel_id.strip():
        raise ValueError('an explicit Yomori channel ID is required')

    def status():
        args = {'channel': channel_id, 'log_lines': 0}
        channels = extract_structured(call_mcp('yomori_status', args, url=url))['channels']
        matches = [row for row in channels if row.get('id') == channel_id]
        if len(matches) != 1:
            raise RuntimeError('Yomori channel ID is missing or ambiguous')
        row = matches[0]
        if (row.get('state') != 'Connected' or row.get('mcpReady') is not True
                or (row.get('width'), row.get('height')) != SIZE
                or row.get('clientMode') != 'direct_gpu'):
            raise RuntimeError('Yomori channel must be direct_gpu, connected, MCP-ready and 1920×1080')
        return tuple(row.get(key) for key in ('id', 'name', 'user', 'clientMode'))

    before = status()
    raw, meta = observe_channel(channel_id, url=url)
    if status() != before:
        raise RuntimeError('Yomori channel status changed during capture')
    if (meta.get('channelId') != channel_id or meta.get('state') != 'Connected'
            or meta.get('clientMode') != before[-1]):
        raise RuntimeError('Yomori frame does not match the requested channel')
    if (meta.get('width'), meta.get('height')) != SIZE or 'xywh' in meta:
        raise RuntimeError('Yomori screenshot must be a full native 1920×1080 frame')
    stamp, seq = meta.get('capturedAtMs'), meta.get('frameSeq')
    age = time.time_ns() // 1_000_000 - stamp if type(stamp) is int else -1
    if not 0 <= age <= MAX_AGE_MS or type(seq) is not int or seq <= 0:
        raise RuntimeError('Yomori frame is stale or missing capture metadata')
    return raw, {'source': 'yomori_channel', 'channel_id': channel_id,
                 'frame_seq': seq, 'age_ms_at_capture': age}


def decode_frame(raw: bytes) -> Image.Image:
    with Image.open(io.BytesIO(raw)) as image:
        if image.format != 'PNG' or image.size != SIZE:
            raise ValueError('expected a native 1920×1080 PNG')
        return image.convert('RGB')


def party_template_hits(features, frame) -> list[str]:
    return [label for label in PARTY_LABELS if features.find_one_feature(
        frame, label, threshold=0.8, horizontal_variance=.006, vertical_variance=.012, limit=1,
    )]


class ReadOnlyPartyFrame:
    """Provide only the pixel queries used by OKWW's own party predicate."""

    def __init__(self, features, frame, in_team):
        self.features = features
        self.frame = frame
        self._in_team = in_team

    def in_team(self):
        return self._in_team(self)

    def find_one(self, label, **kwargs):
        boxes = self.features.find_feature(self.frame, label, limit=1, **kwargs)
        return max(boxes, key=lambda box: box.confidence, default=None)

    def get_feature_by_name(self, label):
        return self.features.get_feature_by_name(self.frame, label)

    def get_box_by_name(self, label):
        return self.features.get_box_by_name(self.frame, label)

    def width_of_screen(self, ratio):
        return int(ratio * self.frame.shape[1])

    def height_of_screen(self, ratio):
        return int(ratio * self.frame.shape[0])


def match_party_hud(image: Image.Image, engine: Path) -> dict:
    catalog = engine / 'assets/coco_annotations.json'
    vendor = engine / 'vendor/ok-script'
    if not catalog.is_file() or not (vendor / 'ok/feature/FeatureSet.py').is_file():
        raise ValueError('expected an installed OKWW-DualPC workshop-engine directory')
    sys.path[:0] = [str(engine), str(vendor)]
    try:
        with redirect_stdout(sys.stderr):
            import numpy as np
            from config import config
            from ok.feature.FeatureSet import FeatureSet
            from src.task.DailyTask import DailyTask

            settings = dict(config['template_matching'])
            settings.pop('coco_feature_json')
            features = FeatureSet(False, str(catalog), **settings)
            frame = np.asarray(image)[:, :, ::-1].copy()  # RGB to OKWW's BGR
            for label in PARTY_LABELS:
                if not features.feature_exists(label):
                    raise RuntimeError(f'OKWW template unavailable: {label}')
            probe = ReadOnlyPartyFrame(features, frame, DailyTask.in_team)
            return {'party_template_hits': party_template_hits(features, frame),
                    'active_team_world': bool(DailyTask.in_team_and_world(probe))}
    finally:
        del sys.path[:2]


def run_matcher(raw: bytes, engine: Path) -> dict:
    python = engine / 'runtime/python.exe'
    script = Path(__file__).resolve()
    result = subprocess.run(
        [str(python), '-E', '-B', str(script), '--match-stdin', '--engine-dir', str(engine)],
        input=raw, stdout=subprocess.PIPE, check=True, timeout=30, cwd=engine,
    )
    return json.loads(result.stdout)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('--match-stdin', action='store_true', help=argparse.SUPPRESS)
    source.add_argument('--channel-id', help='Exact channel ID from game_targets (not the game name)')
    source.add_argument('--png', type=Path, help='Offline native PNG; no network access')
    parser.add_argument('--yomori-url', help='Override the configured Yomori endpoint')
    parser.add_argument('--engine-dir', type=Path, default=ENGINE)
    args = parser.parse_args(argv)
    if not args.channel_id and args.yomori_url:
        parser.error('--yomori-url requires --channel-id')
    engine = args.engine_dir.resolve()
    try:
        if args.match_stdin:
            image = decode_frame(sys.stdin.buffer.read())
            print(json.dumps(match_party_hud(image, engine)))
            return 0
        if args.png:
            raw, source_info = args.png.read_bytes(), {'source': 'offline_png'}
        else:
            from savemyliver.catalog.profile import resolve_yomori_url

            url = resolve_yomori_url(ROOT, yomori_url=args.yomori_url)
            raw, source_info = capture_live(args.channel_id, url)
        recognition = run_matcher(raw, engine)
    except (ImportError, OSError, KeyError, RuntimeError, TypeError, ValueError, subprocess.SubprocessError) as exc:
        parser.exit(1, f'OKWW read-only probe failed: {exc}\n')
    print(json.dumps({**source_info, 'size': SIZE, **recognition,
                      'window_identity_verified': False, 'input_enabled': False}))
    return 0


if __name__ == '__main__':
    sys.path.insert(0, str(ROOT / 'src'))
    raise SystemExit(main())
