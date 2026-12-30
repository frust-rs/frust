#!/usr/bin/env python3
"""Generate the three tab icons as 96x96 RGBA PNGs.

Writes ``assets/icons/{portfolio,insights,markets}.png`` beside this script's
parent directory. Standard library only: each icon is the same outline as its
twin in ``src/ui/icons.rs`` (a 24-unit box, stroke 1.8, round caps), sampled 4x4
per pixel, so the output is byte-for-byte reproducible.

The icons are white on transparent. The Android bottom navigation tints an icon
by its alpha, so the colour is unseen there; the Frust-drawn tab bar of the
desktop preview draws it as it is, on black. Apple builds use SF Symbols.

Run from anywhere: ``python3 scripts/gen_tab_icons.py``.
"""

import math
import os
import struct
import zlib

SIZE = 96
SAMPLES = 4
GRID = 24
HALF_STROKE = 0.9
CURVE_STEPS = 48


def line(*points):
    return list(zip(points, points[1:]))


def arc(cx, cy, r, start, end):
    """Segments along a circle from ``start`` to ``end`` degrees, y down."""
    points = []
    for step in range(CURVE_STEPS + 1):
        angle = math.radians(start + (end - start) * step / CURVE_STEPS)
        points.append((cx + r * math.cos(angle), cy + r * math.sin(angle)))
    return line(*points)


def cubic(a, b, c, d):
    points = []
    for step in range(CURVE_STEPS + 1):
        t = step / CURVE_STEPS
        u = 1 - t
        w = (u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t)
        points.append(tuple(sum(k * p[i] for k, p in zip(w, (a, b, c, d))) for i in (0, 1)))
    return line(*points)


def rounded_rect(x, y, w, h, r):
    left, top, right, bottom = x + r, y + r, x + w - r, y + h - r
    return (
        line((left, y), (right, y))
        + arc(right, top, r, -90, 0)
        + line((x + w, top), (x + w, bottom))
        + arc(right, bottom, r, 0, 90)
        + line((right, y + h), (left, y + h))
        + arc(left, bottom, r, 90, 180)
        + line((x, bottom), (x, top))
        + arc(left, top, r, 180, 270)
    )


def portfolio():
    return rounded_rect(4, 6, 16, 13, 3) + line((4, 10), (20, 10)) + line((15, 14.5), (16.5, 14.5))


def insights():
    whole = arc(12, 12, 8, 0, 270) + line((20, 12), (12, 12), (12, 4))
    corner = line((19.2, 8.5), (15.5, 8.5), (15.5, 4.8))
    start = math.degrees(math.atan2(4.8 - 12, 15.5 - 12))
    end = math.degrees(math.atan2(8.5 - 12, 19.2 - 12))
    return whole + corner + arc(12, 12, 8, start, end)


def markets():
    return (
        arc(12, 12, 8, 0, 360)
        + line((4, 12), (20, 12))
        + cubic((12, 4), (15, 6.5), (15, 17.5), (12, 20))
        + cubic((12, 4), (9, 6.5), (9, 17.5), (12, 20))
    )


def near(segment, x, y):
    """Whether (x, y) is under the round-capped stroke of ``segment``."""
    (ax, ay), (bx, by) = segment
    dx, dy = bx - ax, by - ay
    length = dx * dx + dy * dy
    t = ((x - ax) * dx + (y - ay) * dy) / length if length else 0
    t = min(max(t, 0), 1)
    return (x - ax - t * dx) ** 2 + (y - ay - t * dy) ** 2 <= HALF_STROKE**2


def pixels(segments):
    rows = []
    scale = GRID / SIZE
    for py in range(SIZE):
        row = bytearray()
        for px in range(SIZE):
            hits = 0
            for sample in range(SAMPLES * SAMPLES):
                x = (px + (sample % SAMPLES + 0.5) / SAMPLES) * scale
                y = (py + (sample // SAMPLES + 0.5) / SAMPLES) * scale
                hits += any(near(segment, x, y) for segment in segments)
            alpha = round(255 * hits / (SAMPLES * SAMPLES))
            row += bytes((255, 255, 255, alpha)) if alpha else bytes(4)
        rows.append(bytes(row))
    return rows


def png(rows):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    raw = b"".join(b"\x00" + row for row in rows)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def main():
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "icons")
    os.makedirs(out, exist_ok=True)
    icons = {"portfolio": portfolio(), "insights": insights(), "markets": markets()}
    for name, segments in icons.items():
        path = os.path.join(out, name + ".png")
        with open(path, "wb") as f:
            f.write(png(pixels(segments)))
        print(os.path.normpath(path))


if __name__ == "__main__":
    main()
