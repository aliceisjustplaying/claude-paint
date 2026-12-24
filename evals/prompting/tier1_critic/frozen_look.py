"""The easel's `look`, drawn with Pillow from a finished PNG instead of a live canvas.

Sizes, crops, survey tiles and reply lines follow crates/easel/src/{main,look}.rs. Color, value,
squint, mirror, grid and compare are close matches. Edges, relief and gallery need paint thickness
or the easel's own filters: a snapshot can bring its real relief and gallery renders, and otherwise
the reply says the view is approximate.
"""
import math
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageOps

UNITS = 1000          # a canvas is 1000 units wide
DETAIL = 2.4          # full detail, in pixels per unit
LUMINANCE = (0.2126, 0.7152, 0.0722, 0)
TILE = 500            # a survey tile's longest side, in units
MODES = ("normal", "color", "value", "squint", "edges", "mirror", "relief", "gallery")
FLAGS = ("--crop", "--mode", "--light", "--size", "--grid", "--compare")


def options(args):
    view, rest = {"grid": None, "survey": False}, list(args)
    while rest:
        flag = rest.pop(0)
        if flag == "--survey":
            view["survey"] = True
        elif flag == "--grid" and (not rest or rest[0].startswith("--")):
            view["grid"] = 100.0
        elif flag in FLAGS and rest:
            view[flag[2:]] = rest.pop(0)
        else:
            raise ValueError(f"look: {flag}: unknown option")
    modes = [mode.strip() for mode in view.get("mode", "").split(",") if mode.strip()]
    for mode in modes:
        if mode not in MODES:
            raise ValueError(f"--mode {mode}: normal, value, squint, edges, mirror, relief, gallery (comma-separated)")
    view["mode"] = modes
    view["crop"] = numbers(view["crop"], 4, "--crop", "x0,y0,x1,y1") if "crop" in view else None
    view["light"] = numbers(view["light"], 2, "--light", "azimuth,elevation") if "light" in view else None
    view["size"] = int(float(view["size"])) if "size" in view else None
    view["grid"] = float(view["grid"]) if view["grid"] else None
    if view["survey"] and (view["crop"] or view["size"]):
        raise ValueError("look --survey covers the whole canvas at full detail: no --crop or --size")
    return view


def numbers(text, count, flag, want):
    try:
        values = [float(part) for part in text.split(",")]
    except ValueError:
        values = []
    if len(values) != count or not all(map(math.isfinite, values)):
        raise ValueError(f"{flag} {text}: want {want}")
    return values


def blur(image, radius):
    """look.rs's blur: three box passes."""
    for _ in range(3):
        image = image.filter(ImageFilter.BoxBlur(max(round(radius * 0.6), 1)))
    return image


def shade(image, azimuth, elevation):
    """Light the picture's own lightness as if it were relief."""
    gray = image.convert("L").filter(ImageFilter.GaussianBlur(0.7))
    dx, dy = math.cos(math.radians(azimuth)), -math.sin(math.radians(azimuth))
    near = ImageChops.offset(gray, round(dx * 1.5), round(dy * 1.5))
    slope = ImageChops.subtract(gray, near, scale=2 * max(math.sin(math.radians(elevation)), 0.2), offset=128)
    return ImageChops.overlay(image, Image.merge("RGB", [slope] * 3))


def edge_map(image):
    """Hard edges orange, soft edges blue, over a dim gray."""
    gray = image.convert("L")

    def gradient(radius):
        soft = blur(gray, radius)
        return ImageChops.lighter(ImageChops.difference(soft, ImageChops.offset(soft, 1, 0)),
                                  ImageChops.difference(soft, ImageChops.offset(soft, 0, 1)))
    hard = gradient(1).point(lambda v: min(255, v * 6))
    soft = ImageChops.subtract(gradient(5).point(lambda v: min(255, v * 20)), hard)
    base = Image.merge("RGB", [gray.point(lambda v: v * 0.3)] * 3)
    lines = Image.merge("RGB", [hard, ImageChops.add(hard.point(lambda v: v * 0.55), soft.point(lambda v: v * 0.45)), soft])
    return ImageChops.lighter(base, lines)


def draw_grid(image, step, box, scale, mirror):
    pen = ImageDraw.Draw(image)
    for axis, (low, high) in enumerate(((box[0], box[2]), (box[1], box[3]))):
        at = math.ceil(low / step) * step
        while at <= high:
            offset = round((at - low) * scale)
            if axis == 0:
                offset = image.width - 1 - offset if mirror else offset
                pen.line([(offset, 0), (offset, image.height)], fill=(255, 255, 255))
                pen.text((offset + 3, 2), f"{at:g}", fill=(255, 255, 0), stroke_width=1, stroke_fill=(0, 0, 0))
            else:
                pen.line([(0, offset), (image.width, offset)], fill=(255, 255, 255))
                pen.text((3, offset + 2), f"{at:g}", fill=(255, 255, 0), stroke_width=1, stroke_fill=(0, 0, 0))
            at += step


class Frozen:
    """A snapshot in a studio folder: painting.png, and relief.png and gallery.png if it has them."""

    def __init__(self, studio):
        self.studio = Path(studio)
        self.out = self.studio / "out/easel/painting"
        self.count = 0

    def source(self, view):
        """The picture under the light asked for, and whether that light is only approximate."""
        light = next((mode for mode in ("relief", "gallery") if mode in view["mode"]), None)
        render = self.studio / f"{light}.png"
        if light and render.is_file() and not view["light"]:
            return Image.open(render).convert("RGB"), False
        if not light and not view["light"]:
            # the easel judges value in the gallery light
            lit = self.studio / "gallery.png"
            return Image.open(lit if "value" in view["mode"] and lit.is_file() else self.studio / "painting.png").convert("RGB"), False
        image = Image.open(self.studio / "painting.png").convert("RGB")
        azimuth, elevation = view["light"] or ((135, 25) if light == "relief" else (115, 55))
        return shade(image, azimuth, elevation), True

    def render(self, view, crop=None):
        image, approximate = self.source(view)
        scale = image.width / UNITS
        height = image.height / scale
        box = crop or (0, 0, UNITS, height)
        x0, x1 = (min(max(round(x * scale), 0), image.width) for x in (box[0], box[2]))
        y0, y1 = (min(max(round(y * scale), 0), image.height) for y in (box[1], box[3]))
        if x1 <= x0 or y1 <= y0:
            raise ValueError("--crop is empty or outside the canvas")
        image = image.crop((x0, y0, x1, y1))
        longest = max(image.size)
        if crop:
            size = min(round(longest * min(1, DETAIL / scale)), min(max(view["size"] or 1200, 1), 1200))
        else:
            size = min(max(view["size"] or 1000, 1), 1600)
        if longest > size:
            image = image.resize([max(1, round(side * size / longest)) for side in image.size], Image.BOX)
        if "squint" in view["mode"]:
            image = blur(image, max(max(image.size) * 0.012, 2))
        if "value" in view["mode"]:
            image = image.convert("L", LUMINANCE).convert("RGB")
        if "edges" in view["mode"]:
            image = edge_map(image)
        if "mirror" in view["mode"]:
            image = ImageOps.mirror(image)
        shown = image.width / ((x1 - x0) / scale)
        if view["grid"]:
            seen = (x0 / scale, y0 / scale, x1 / scale, y1 / scale)
            draw_grid(image, view["grid"], seen, shown, "mirror" in view["mode"])
        return image, shown, approximate

    def save(self, image):
        self.count += 1
        path = self.out / f"look-{self.count:04d}.png"
        path.parent.mkdir(parents=True, exist_ok=True)
        image.save(path)
        return f"{path.relative_to(self.studio)} ({image.width}x{image.height}"

    def look(self, args):
        view = options(args)
        if view["survey"]:
            return self.survey(view)
        image, scale, approximate = self.render(view, view["crop"])
        if view.get("compare"):
            earlier = Image.open(view["compare"]).convert("RGB")
            earlier = earlier.resize((max(1, round(earlier.width * image.height / earlier.height)), image.height), Image.LANCZOS)
            pair = Image.new("RGB", (earlier.width + 8 + image.width, image.height), "white")
            pair.paste(earlier, (0, 0))
            pair.paste(image, (earlier.width + 8, 0))
            image = pair
        said = self.save(image) + ", 0.01s)"
        if view["crop"]:
            said += f"; scale {scale:.4f} x {scale:.4f} px/unit"
        return said + ("\nThis light is approximated from the picture's color." if approximate else "")

    def survey(self, view):
        with Image.open(self.studio / "painting.png") as image:
            height = image.height * UNITS / image.width
        columns, rows = math.ceil(UNITS / TILE), max(1, math.ceil(height / TILE))
        wide, high = UNITS / columns, height / rows
        lines = [f"survey: {rows} rows x {columns} columns of {wide:.0f} x {high:.0f} units, at full detail"]
        for row in range(rows):
            for column in range(columns):
                crop = (column * wide, row * high, (column + 1) * wide, (row + 1) * high)
                image, _, _ = self.render(view, crop)
                lines.append(f"{self.save(image)}): row {row + 1} column {column + 1} ({','.join(f'{edge:g}' for edge in crop)})")
        return "\n".join(lines)
