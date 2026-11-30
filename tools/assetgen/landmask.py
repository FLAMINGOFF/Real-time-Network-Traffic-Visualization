"""Generate the bundled land/border texture from Natural Earth 1:110m v5.1.2."""
import argparse
import hashlib
import json
import math
import struct
import zlib
from pathlib import Path

WIDTH, HEIGHT = 2048, 1024
LAND = "9e0729ee253ca7d7a5c4ae9395fb1902264c5377c52e224d13dd85010e2835d9"
BORDERS = "d42479fd79552cca4eec7f85fcdca717a790d29ff06be7676f1af0568c6d3f7c"


def geometries(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"Unexpected Natural Earth input: {path}")
    return [f["geometry"] for f in json.loads(data)["features"]]


def pixel(point):
    lon, lat = point[:2]
    return ((lon + 180) * WIDTH / 360, (90 - lat) * HEIGHT / 180)


def polygon(rows, rings):
    cuts = [[] for _ in range(HEIGHT)]
    for ring in rings:
        points = list(map(pixel, ring))
        for (x1, y1), (x2, y2) in zip(points, points[1:]):
            for y in range(max(0, math.ceil(min(y1, y2) - 0.5)),
                           min(HEIGHT, math.ceil(max(y1, y2) - 0.5))):
                cuts[y].append(x1 + (y + 0.5 - y1) * (x2 - x1) / (y2 - y1))
    for y, coords in enumerate(cuts):
        coords.sort()
        for left, right in zip(coords[::2], coords[1::2]):
            a, b = max(0, math.ceil(left - 0.5)), min(WIDTH, math.ceil(right - 0.5))
            rows[y][a:b] = bytes([176]) * (b - a)


def border(rows, line):
    points = list(map(pixel, line))
    for (x1, y1), (x2, y2) in zip(points, points[1:]):
        if abs(x2 - x1) > WIDTH / 2:
            continue
        steps = max(1, math.ceil(max(abs(x2 - x1), abs(y2 - y1))))
        for i in range(steps + 1):
            x, y = int(x1 + (x2 - x1) * i / steps), int(y1 + (y2 - y1) * i / steps)
            if 0 <= x < WIDTH and 0 <= y < HEIGHT and rows[y][x]:
                rows[y][x] = 255


def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("land", "borders", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    rows = [bytearray(WIDTH) for _ in range(HEIGHT)]
    for g in geometries(args.land, LAND):
        for rings in [g["coordinates"]] if g["type"] == "Polygon" else g["coordinates"]:
            polygon(rows, rings)
    for g in geometries(args.borders, BORDERS):
        for line in [g["coordinates"]] if g["type"] == "LineString" else g["coordinates"]:
            border(rows, line)
    header = struct.pack(">2I5B", WIDTH, HEIGHT, 8, 0, 0, 0, 0)
    pixels = zlib.compress(b"".join(b"\0" + row for row in rows), level=9)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
                            + chunk(b"IDAT", pixels) + chunk(b"IEND", b""))


if __name__ == "__main__":
    main()
