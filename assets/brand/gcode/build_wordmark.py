"""Generate GCode wordmark/lockup assets from a system font.

Traces "GCode" letterforms to vector paths via trace_helpers and emits the
wordmark/lockup SVG + PNG variants consumed by the app and NSH bundle.
"""
import json
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont, ImageOps, ImageChops

OUT = Path(__file__).resolve().parent
sys.path.insert(0, str(OUT))
import trace_helpers as trace  # noqa: E402
from render_helpers import path_d  # noqa: E402

FONT_CANDIDATES = [
    "/System/Library/Fonts/Avenir Next.ttc",
    "/System/Library/Fonts/HelveticaNeue.ttc",
    "C:/Windows/Fonts/segoeuib.ttf",
    "C:/Windows/Fonts/seguisb.ttf",
    "C:/Windows/Fonts/segoeui.ttf",
]
CONTENT_HEIGHT = 256
PADDING = 12


def load_font():
    for p in FONT_CANDIDATES:
        try:
            return ImageFont.truetype(p, 320)
        except OSError:
            continue
    raise RuntimeError("no usable font")


def trace_word():
    font = load_font()
    img = Image.new("L", (2400, 700), 255)
    draw = ImageDraw.Draw(img)
    x, tracking = 100, 26
    for ch in "GCode":
        draw.text((x, 120), ch, font=font, fill=0)
        x += draw.textlength(ch, font=font) + tracking
    bounds = img.point(lambda v: 255 if v < 128 else 0).getbbox()
    field = ImageOps.expand(img.crop(bounds), border=8, fill=255)
    loops = [l for l in trace.link(trace.marching_squares(field)) if abs(trace.area(l)) > 40]
    shapes = sorted(
        (trace.simplify(trace.smooth_loop(l, radius=2, passes=1), 0.32) for l in loops),
        key=lambda s: min(px for px, _ in s),
    )
    x0 = min(px for s in shapes for px, _ in s)
    y0 = min(py for s in shapes for _, py in s)
    x1 = max(px for s in shapes for px, _ in s)
    y1 = max(py for s in shapes for _, py in s)
    scale = CONTENT_HEIGHT / (y1 - y0)
    norm = [[(round((px - x0) * scale + PADDING, 3), round((py - y0) * scale + PADDING, 3)) for px, py in s] for s in shapes]
    return {
        "word": "GCode",
        "viewBox": [0, 0, round((x1 - x0) * scale + PADDING * 2, 3), CONTENT_HEIGHT + PADDING * 2],
        "shapes": norm,
    }
