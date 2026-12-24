#!/usr/bin/env -S uv run --quiet --no-project --script
# /// script
# requires-python = ">=3.10"
# dependencies = ["Pillow==12.3.0"]
# ///
"""Draw the four synthetic demo pictures. They exercise the plumbing; they calibrate nothing."""
from pathlib import Path
import random

from PIL import Image, ImageDraw

SIZE = (1200, 900)


def strokes(pen, rng, count, colors, box, width):
    for _ in range(count):
        x, y = rng.uniform(box[0], box[2]), rng.uniform(box[1], box[3])
        pen.line([(x, y), (x + rng.uniform(-90, 90), y + rng.uniform(-25, 25))], fill=rng.choice(colors), width=rng.randint(*width))


def draw(name):
    rng = random.Random(name)
    image = Image.new("RGB", SIZE, (222, 214, 196))
    pen = ImageDraw.Draw(image)
    if name == "unfinished":
        pen.ellipse((380, 220, 760, 640), outline=(120, 100, 80), width=5)
        pen.line([(0, 610), (1200, 590)], fill=(120, 100, 80), width=5)
        strokes(pen, rng, 12, [(170, 150, 120)], (400, 260, 700, 600), (8, 14))
    elif name == "quiet":
        strokes(pen, rng, 160, [(228, 220, 204), (214, 208, 194), (204, 204, 198)], (0, 0, *SIZE), (20, 46))
        strokes(pen, rng, 9, [(150, 92, 74)], (520, 380, 700, 470), (10, 18))
    else:
        for top in range(0, 900, 60):
            shade = top // 8
            strokes(pen, rng, 60, [(60 + shade, 84 + shade // 2, 110), (80 + shade, 90 + shade // 2, 96)],
                    (0, top, 1200, top + 60), (14, 34))
        strokes(pen, rng, 120, [(196, 120, 60), (170, 84, 50), (214, 158, 92)], (400, 260, 780, 640), (10, 24))
        if name == "cutoff":
            pen.rectangle((820, 0, 1200, 900), fill=(222, 214, 196))
    return image


if __name__ == "__main__":
    for name in ("unfinished", "cutoff", "developed", "quiet"):
        draw(name).quantize(32).save(Path(__file__).parent / f"{name}.png", optimize=True)
