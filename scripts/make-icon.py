#!/usr/bin/env python3
"""Draws the placeholder app icon (assets/icons/icon.png, .icns and .ico). Stdlib only."""
import math, os, shutil, struct, subprocess, sys, tempfile, zlib

SIZE = 1024
OUT = os.path.join(os.path.dirname(__file__), "..", "assets", "icons")


def rounded_rect(x, y, half, radius):
    qx, qy = abs(x) - half + radius, abs(y) - half + radius
    return math.hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - radius


def segment(x, y, ax, ay, bx, by, width):
    px, py, dx, dy = x - ax, y - ay, bx - ax, by - ay
    t = max(0.0, min(1.0, (px * dx + py * dy) / (dx * dx + dy * dy)))
    return math.hypot(px - dx * t, py - dy * t) - width


def cover(d):
    return max(0.0, min(1.0, 0.5 - d))


def pixel(x, y):
    c = SIZE / 2
    bg = cover(rounded_rect(x - c, y - c, SIZE * 0.41, SIZE * 0.09))
    if bg == 0:
        return (0, 0, 0, 0)
    t = y / SIZE
    r, g, b = 30 + 20 * t, 27 + 12 * t, 75 + 55 * t
    mark = max(
        cover(segment(x, y, 330, 380, 480, 512, 46)),
        cover(segment(x, y, 480, 512, 330, 644, 46)),
        cover(segment(x, y, 540, 660, 700, 660, 40)),
    )
    r, g, b = (r + (245 - r) * mark, g + (158 - g) * mark, b + (11 - b) * mark)
    return (round(r), round(g), round(b), round(255 * bg))


def png(path, size):
    scale = SIZE / size
    rows = []
    for y in range(size):
        row = bytearray([0])
        for x in range(size):
            row.extend(pixel((x + 0.5) * scale, (y + 0.5) * scale))
        rows.append(bytes(row))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(data)
    return data


def main():
    os.makedirs(OUT, exist_ok=True)
    png(os.path.join(OUT, "icon.png"), 1024)
    entries = [(s, png(os.path.join(OUT, f"{s}x{s}.png"), s)) for s in (32, 128, 256)]
    header = struct.pack("<HHH", 0, 1, len(entries))
    offset, dirs, blobs = 6 + 16 * len(entries), b"", b""
    for s, blob in entries:
        dirs += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
        blobs += blob
    with open(os.path.join(OUT, "icon.ico"), "wb") as f:
        f.write(header + dirs + blobs)
    if sys.platform == "darwin" and shutil.which("iconutil"):
        with tempfile.TemporaryDirectory() as tmp:
            iconset = os.path.join(tmp, "icon.iconset")
            os.mkdir(iconset)
            for s in (16, 32, 128, 256, 512):
                png(os.path.join(iconset, f"icon_{s}x{s}.png"), s)
                png(os.path.join(iconset, f"icon_{s}x{s}@2x.png"), s * 2)
            subprocess.run(["iconutil", "-c", "icns", iconset, "-o", os.path.join(OUT, "icon.icns")], check=True)


if __name__ == "__main__":
    main()
