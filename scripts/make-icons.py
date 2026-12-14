#!/usr/bin/env python3
"""Draws the application icons from the red logo.

Writes crates/varetelling/icon.ico (Windows) and AppIcon.icns (macOS). Run it
on a Mac after the logo changes; it uses only the standard library and the
system's Quick Look and iconutil, and commits nothing.

    python3 scripts/make-icons.py

Each size is drawn from the SVG at that size rather than scaled down, so
small sizes stay sharp. Below 64 pixels the hairline and "DESIGN" would be
sub-pixel smudges, so those sizes show the "Scala Bad" wordmark alone, as
large as it fits.

Windows: the logo on a transparent square, the convention for Windows icons.
macOS: the logo on a white rounded tile with a soft shadow, on Apple's icon
grid (an 824-unit tile centred in 1024).

Quick Look flattens SVG renderings onto white, so transparency is recovered:
each layer is drawn in one colour on white, and how far a pixel is from white
gives its coverage.
"""

import re
import shutil
import struct
import subprocess
import tempfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOGO = ROOT / "crates/ui/assets/logo/scala-bad-red.svg"
OUT = ROOT / "crates/varetelling"
RED = (0xE3, 0x06, 0x13)

# Below this pixel size an icon shows the wordmark alone.
WORDMARK_BELOW = 64

# The logo's elements that aren't part of the "Scala Bad" wordmark: the
# hairline and the letters of "DESIGN".
NOT_WORDMARK = ["Rectangle_230", "Path_744", "Path_745", "Path_746",
                "Rectangle_231", "Path_747", "Path_748"]

# Apple's macOS icon grid, in a 1024-unit canvas.
TILE_INSET, TILE_RADIUS = 100, 185.4


# --- PNG --------------------------------------------------------------------

def read_png(path):
    """Decodes an 8-bit RGBA PNG into (width, height, rows of bytearrays)."""
    data = path.read_bytes()
    pos, idat = 8, b""
    while pos < len(data):
        length, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + length]
        if kind == b"IHDR":
            width, height, depth, colour, *_ = struct.unpack(">IIBBBBB", body)
            assert (depth, colour) == (8, 6), f"{path}: not 8-bit RGBA"
        elif kind == b"IDAT":
            idat += body
        pos += 12 + length
    raw, stride = zlib.decompress(idat), width * 4
    rows, prev, i = [], bytearray(stride), 0
    for _ in range(height):
        kind, line = raw[i], bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = line[x - 4] if x >= 4 else 0
            b = prev[x]
            c = prev[x - 4] if x >= 4 else 0
            if kind == 1:
                line[x] = (line[x] + a) & 255
            elif kind == 2:
                line[x] = (line[x] + b) & 255
            elif kind == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif kind == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                pred = a if pa <= pb and pa <= pc else b if pb <= pc else c
                line[x] = (line[x] + pred) & 255
        rows.append(line)
        prev = line
    return width, height, rows


def write_png(width, height, rows):
    def chunk(kind, body):
        return (struct.pack(">I", len(body)) + kind + body
                + struct.pack(">I", zlib.crc32(kind + body)))
    raw = b"".join(b"\0" + bytes(row) for row in rows)
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


# --- SVG --------------------------------------------------------------------

def logo_body(wordmark_only):
    """The logo's markup inside its root element, in its 207 x 70 viewBox."""
    svg = LOGO.read_text()
    body = svg[svg.index(">", svg.index("<svg")) + 1:svg.rindex("</svg>")]
    if wordmark_only:
        for element in NOT_WORDMARK:
            body = re.sub(rf'<(rect|path) id="{element}"[^>]*/>', "", body)
    return body


def logo(wordmark_only, x, y, width, colour="#e30613"):
    """The logo placed at (x, y), `width` units wide, cropped to its ink."""
    left, top, right, bottom = INK[wordmark_only]
    height = width * (bottom - top) / (right - left)
    body = logo_body(wordmark_only).replace("#e30613", colour)
    return (f'<svg x="{x}" y="{y}" width="{width}" height="{height}" '
            f'viewBox="{left} {top} {right - left} {bottom - top}" '
            f'preserveAspectRatio="none">{body}</svg>'), height


def document(content, size=1024):
    return ('<svg xmlns="http://www.w3.org/2000/svg" '
            'xmlns:xlink="http://www.w3.org/1999/xlink" '
            f'width="{size}" height="{size}" viewBox="0 0 {size} {size}">'
            f"{content}</svg>")


def render(svg, pixels, work):
    """Draws `svg` at `pixels` square with Quick Look, onto white."""
    source = work / f"layer-{next(COUNTER)}.svg"
    source.write_text(svg)
    out = work / str(pixels)
    out.mkdir(exist_ok=True)
    subprocess.run(["qlmanage", "-t", "-s", str(pixels), "-o", str(out),
                    str(source)], check=True, capture_output=True)
    width, height, rows = read_png(out / f"{source.name}.png")
    assert (width, height) == (pixels, pixels), (width, height, pixels)
    return rows


def coverage(rows, channel):
    """How much of each pixel a one-colour layer drawn on white covers."""
    ink = {0: 0, 1: RED[1], 2: RED[2]}[channel]
    return [[max(0.0, min(1.0, (255 - row[x + channel]) / (255 - ink)))
             for x in range(0, len(row), 4)] for row in rows]


def measure_ink(wordmark_only, work):
    """The logo's inked box, in its own viewBox units."""
    pixels, scale = 2070, 10  # 10 pixels per unit across the 207-unit width
    body = logo_body(wordmark_only)
    svg = ('<svg xmlns="http://www.w3.org/2000/svg" '
           f'width="{pixels}" height="{pixels}" viewBox="0 0 207 207">'
           f"{body}</svg>")
    ink = coverage(render(svg, pixels, work), 1)
    ys = [y for y, row in enumerate(ink) if max(row) > 0.02]
    xs = [x for x in range(pixels) if any(ink[y][x] > 0.02 for y in ys)]
    return (xs[0] / scale, ys[0] / scale,
            (xs[-1] + 1) / scale, (ys[-1] + 1) / scale)


# --- Icons ------------------------------------------------------------------

def windows_png(pixels, work):
    """The red logo on a transparent square, a little margin at the sides."""
    wordmark_only = pixels < WORDMARK_BELOW
    margin = 1024 * (0.02 if wordmark_only else 0.04)
    placed, height = logo(wordmark_only, margin, 0, 1024 - 2 * margin)
    placed = placed.replace('y="0"', f'y="{(1024 - height) / 2}"', 1)
    alpha = coverage(render(document(placed), pixels, work), 1)
    rows = [bytearray(b"".join(bytes((*RED, round(a * 255))) if a else bytes(4)
                               for a in row)) for row in alpha]
    return write_png(pixels, pixels, rows)


def mac_png(pixels, work):
    """The red logo on a white rounded tile with a soft shadow."""
    wordmark_only = pixels < WORDMARK_BELOW
    size = 1024 - 2 * TILE_INSET
    tile = (f'<rect x="{TILE_INSET}" y="{TILE_INSET}" width="{size}" '
            f'height="{size}" rx="{TILE_RADIUS}" fill="#000"/>')
    width = size * (0.86 if wordmark_only else 0.76)
    placed, height = logo(wordmark_only, (1024 - width) / 2, 0, width)
    placed = placed.replace('y="0"', f'y="{(1024 - height) / 2}"', 1)
    shadow = ('<defs><filter id="s" x="-20%" y="-20%" width="140%" '
              'height="140%"><feGaussianBlur stdDeviation="14"/></filter>'
              '</defs><g filter="url(#s)" opacity="0.32" '
              'transform="translate(0 12)">' + tile + "</g>")

    ink = coverage(render(document(placed), pixels, work), 1)
    covered = coverage(render(document(tile), pixels, work), 0)
    shade = coverage(render(document(shadow), pixels, work), 0)

    rows = []
    for ink_row, tile_row, shade_row in zip(ink, covered, shade):
        row = bytearray()
        for i, t, s in zip(ink_row, tile_row, shade_row):
            # The tile (white, with the logo on it) over a black shadow.
            alpha = t + s * (1 - t)
            if alpha <= 0:
                row += bytes(4)
                continue
            face = [255 * (1 - i) + c * i for c in RED]
            row += bytes([round(c * t / alpha) for c in face]
                         + [round(alpha * 255)])
        rows.append(row)
    return write_png(pixels, pixels, rows)


def write_ico(images, path):
    header = struct.pack("<HHH", 0, 1, len(images))
    offset, entries, data = 6 + 16 * len(images), b"", b""
    for pixels, png in images:
        entries += struct.pack("<BBBBHHII", pixels % 256, pixels % 256, 0, 0,
                               1, 32, len(png), offset + len(data))
        data += png
    path.write_bytes(header + entries + data)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        INK[False] = measure_ink(False, work)
        INK[True] = measure_ink(True, work)

        windows = [(p, windows_png(p, work))
                   for p in (256, 128, 64, 48, 32, 24, 16)]
        write_ico(windows, OUT / "icon.ico")

        iconset = work / "AppIcon.iconset"
        iconset.mkdir()
        drawn = {}
        for points in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                pixels = points * scale
                if pixels not in drawn:
                    drawn[pixels] = mac_png(pixels, work)
                suffix = "@2x" if scale == 2 else ""
                (iconset / f"icon_{points}x{points}{suffix}.png").write_bytes(
                    drawn[pixels])
        subprocess.run(["iconutil", "-c", "icns", "-o",
                        str(OUT / "AppIcon.icns"), str(iconset)], check=True)

        preview = ROOT / "target/icons"
        shutil.rmtree(preview, ignore_errors=True)
        preview.mkdir(parents=True)
        for pixels, png in windows:
            (preview / f"windows-{pixels}.png").write_bytes(png)
        for pixels, png in drawn.items():
            (preview / f"macos-{pixels}.png").write_bytes(png)
    print(f"Wrote {OUT / 'icon.ico'} and {OUT / 'AppIcon.icns'}; "
          f"previews in {preview}")


INK = {}
COUNTER = iter(range(1_000_000))

if __name__ == "__main__":
    main()
