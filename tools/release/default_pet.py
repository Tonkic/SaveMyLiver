"""Render the project's original small geometric companion, with no external assets."""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from default_pet_layout import BUILTIN_PET_MOODS
from PIL import Image, ImageDraw

MOODS = dict(zip(BUILTIN_PET_MOODS, ("#8af4df", "#81d7ff", "#ffda94", "#c3b2ff", "#a4f596", "#ff969e"),
                 strict=True))


def frame(mood: str, lift: int) -> Image.Image:
    ink, coat, gold, visor = "#251e36", "#5c5384", "#f1b9ad", "#182c47"
    light = MOODS[mood]
    scale = 3
    image = Image.new("RGBA", (256 * scale, 256 * scale))
    draw = ImageDraw.Draw(image)

    def box(rect):
        x, y, xx, yy = rect
        return tuple(int(v * scale) for v in (x, y + lift, xx, yy + lift))

    def line(points, color, width=5):
        draw.line([(x * scale, (y + lift) * scale) for x, y in points],
                  fill=color, width=width * scale, joint="curve")

    def ellipse(rect, fill, outline=None):
        draw.ellipse(box(rect), fill=fill, outline=outline, width=4 * scale)

    def rounded(rect, radius, fill, outline=None):
        draw.rounded_rectangle(box(rect), radius=radius * scale, fill=fill, outline=outline, width=4 * scale)

    def polygon(points, fill):
        shape = [(x * scale, (y + lift) * scale) for x, y in points]
        draw.polygon(shape, fill=fill)
        draw.line([*shape, shape[0]], fill=ink, width=4 * scale, joint="curve")

    # A tiny gravity-defying pilot; the visor and antenna change with real task state.
    ellipse((64, 220, 192, 232), (40, 27, 56, 65))
    rounded((70, 160, 186, 216), 28, coat, ink)
    rounded((77, 201, 121, 223), 11, "#82759e", ink)
    rounded((135, 201, 179, 223), 11, "#82759e", ink)
    polygon([(57, 101), (51, 44), (108, 64)], gold)
    polygon([(196, 101), (202, 44), (148, 64)], gold)
    rounded((43, 67, 213, 186), 54, "#f7d7cf", ink)
    line([(116, 68), (129, 37), (147, 28)], ink)
    ellipse((140, 17, 158, 35), light, ink)
    rounded((53, 93, 203, 151), 23, visor, ink)
    rounded((62, 101, 193, 141), 17, "#234660")
    for x in (95, 155):
        if mood == "done":
            line([(x - 11, 125), (x, 112), (x + 11, 125)], light, 5)
        elif mood in {"waiting", "error"}:
            ellipse((x - 5, 113, x + 5, 130), light)
        elif mood == "thinking":
            line([(x - 8, 120), (x + 9, 120)], light, 4)
        else:
            rounded((x - 8, 112, x + 7, 128), 5, light)
    ellipse((68, 151, 89, 164), "#edb1ad")
    ellipse((167, 151, 188, 164), "#edb1ad")
    if mood == "error":
        ellipse((122, 158, 134, 172), ink)
    elif mood == "waiting":
        line([(122, 167), (134, 167)], ink, 3)
    else:
        line([(121, 160), (127, 167), (136, 160)], ink, 3)
    rounded((102, 184, 154, 196), 5, "#342e52")
    for i in range(4):
        ellipse((111 + i * 11, 187, 115 + i * 11, 191), light)
    return image.resize((256, 256), Image.Resampling.LANCZOS)


def build_pet(destination: Path) -> None:
    destination.mkdir(parents=True, exist_ok=True)
    for mood in MOODS:
        frames = [frame(mood, lift) for lift in (0, -2, -4, -2)]
        frames[0].save(destination / f"{mood}.gif", save_all=True, append_images=frames[1:],
                       duration=[155, 155, 155, 155], loop=0, disposal=2)
    (destination / "pet.json").write_text(json.dumps({
        "name": "护肝酱", "accent": "#E39C5B", "pixel_art": False,
        "idle_lines": ["点我查看当前任务。"],
    }, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    build_pet(parser.parse_args().destination)
