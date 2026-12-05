"""Produce transient historical previews; never read or write evidence files."""

import base64
import binascii
import io
import json
import sys
import warnings

from PIL import Image, ImageOps

# Long edge, linear scale cap, JPEG quality. Small ROIs also age.
TIERS = ((960, 0.75, 76), (480, 0.5, 55), (192, 0.25, 36))
MAX_ENCODED = 16 * 1024 * 1024
MAX_PIXELS = 16_000_000


def preview(data: str, tier: int) -> str | None:
    """Return a JPEG data URL, or None for an invalid/unsupported frame."""
    if not isinstance(data, str) or len(data) > MAX_ENCODED or not 0 <= tier < len(TIERS):
        return None
    try:
        raw = base64.b64decode(data, validate=True)
        with warnings.catch_warnings(), Image.open(io.BytesIO(raw)) as image:
            warnings.simplefilter('error', Image.DecompressionBombWarning)
            if (image.width * image.height > MAX_PIXELS or image.format not in
                    {'PNG', 'JPEG', 'WEBP'} or getattr(image, 'is_animated', False)):
                return None
            edge, fraction, quality = TIERS[tier]
            scale = min(edge / max(image.size), fraction)
            image.thumbnail(tuple(max(1, int(n * scale)) for n in image.size), Image.Resampling.LANCZOS)
            small = ImageOps.exif_transpose(image).convert('RGBA')
            rgb = Image.new('RGB', small.size, 'white')
            rgb.paste(small, mask=small.getchannel('A'))
            output = io.BytesIO()
            rgb.save(output, 'JPEG', quality=quality, optimize=True)
            return 'data:image/jpeg;base64,' + base64.b64encode(output.getvalue()).decode('ascii')
    except (ValueError, OSError, SyntaxError, binascii.Error, Image.DecompressionBombError,
            Image.DecompressionBombWarning):
        return None


def main() -> None:
    """One bounded JSON line per selected image; stdout is an internal pipe only."""
    for line in sys.stdin.buffer:
        data, tier = json.loads(line)
        print(json.dumps(preview(data, tier)), flush=True)


if __name__ == '__main__':
    main()
