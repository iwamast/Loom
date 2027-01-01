"""Makes the icon of Loom from its drawing: pip install resvg-py pillow, then python tools/make_icon.py

Each size is drawn by itself, which is sharper than making a large one smaller.
"""
import io, struct
from pathlib import Path

import resvg_py
from PIL import Image

DIR = Path(__file__).resolve().parents[1] / "crates/app/assets"
SIZES = [16, 20, 24, 28, 32, 40, 48, 60, 64, 96, 128, 256]


def entry(svg, n):
    png = bytes(resvg_py.svg_to_bytes(svg_string=svg, width=n, height=n))
    i = Image.open(io.BytesIO(png)).convert("RGBA")
    assert i.size == (n, n)
    if n == 256:
        return png
    # Small ones as plain pixels, which every part of Windows reads: blue first, from the bottom up, and then an empty mask.
    px = i.transpose(Image.Transpose.FLIP_TOP_BOTTOM).tobytes("raw", "BGRA")
    return struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, len(px), 0, 0, 0, 0) + px + bytes((n + 31) // 32 * 4 * n)


def main():
    svg = (DIR / "icon.svg").read_text("utf-8")
    all = [(n, entry(svg, n)) for n in SIZES]
    head, at = struct.pack("<HHH", 0, 1, len(all)), 6 + 16 * len(all)
    for n, data in all:
        head += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(data), at)
        at += len(data)
    (DIR / "loom.ico").write_bytes(head + b"".join(d for _, d in all))


if __name__ == "__main__":
    main()
