"""Regenerate the Finder layout and its two background resolutions."""
import math
import struct
import zlib
from pathlib import Path

from ds_store import DSStore
from mac_alias import Alias, TargetInfo, VolumeInfo
from mac_alias.utils import mac_epoch


ROOT = Path(__file__).resolve().parent
WIDTH, HEIGHT = 560, 320


def line_distance(x, y, ax, ay, bx, by):
    dx, dy = bx - ax, by - ay
    location = max(0, min(1, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)))
    return math.hypot(x - ax - location * dx, y - ay - location * dy)


def background(scale):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    width, height = WIDTH * scale, HEIGHT * scale
    pixels = bytearray()
    for row in range(height):
        pixels.append(0)
        y = (row + 0.5) / scale
        for col in range(width):
            x = (col + 0.5) / scale
            light = max(0, 1 - math.hypot((x - 280) / 360, (y - 150) / 250))
            base = (int(18 + 9 * light), int(28 + 13 * light), int(44 + 16 * light))
            alpha = 0
            if 237 < x < 321 and 125 < y < 166:
                distance = min(line_distance(x, y, *ends) for ends in (
                    (241, 146, 316, 146), (299, 129, 316, 146), (299, 163, 316, 146)))
                alpha = min(1, max(0, 2 + 0.5 / scale - distance) * scale)
            pixels.extend(round(c + (fg - c) * alpha) for c, fg in zip(base, (111, 216, 224)))
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(pixels, 9)) + chunk(b"IEND", b"")


def layout():
    volume = VolumeInfo("NetGlobe", mac_epoch, b"H+", 0, 0, b"\0\0", posix_path="/Volumes/NetGlobe")
    target = TargetInfo(0, "background.png", 0, 0, mac_epoch, b"\0" * 4, b"PNGf",
                        folder_name=".background", posix_path="/.background/background.png",
                        carbon_path=b"NetGlobe:.background:\0background.png")
    alias = Alias(volume=volume, target=target).to_bytes()
    with DSStore.open(str(ROOT / "DS_Store"), "w+") as store:
        store["."]["vSrn"] = ("long", 1)
        store["."]["vstl"] = ("type", b"icnv")
        store["."]["bwsp"] = dict(ShowSidebar=False, ShowToolbar=False, ShowStatusBar=False,
                                    ShowPathbar=False, ShowTabView=False,
                                    WindowBounds="{{120, 140}, {560, 320}}")
        store["."]["icvp"] = dict(viewOptionsVersion=1, backgroundType=2, backgroundImageAlias=alias,
                                    iconSize=96.0, textSize=14.0, labelOnBottom=True, showItemInfo=False,
                                    showIconPreview=True, arrangeBy="none", gridSpacing=100.0)
        store["NetGlobe.app"]["Iloc"] = (140, 146)
        store["Applications"]["Iloc"] = (420, 146)


if __name__ == "__main__":
    destination = ROOT / ".background"
    destination.mkdir(exist_ok=True)
    for resolution, filename in [(1, "background.png"), (2, "background@2x.png")]:
        (destination / filename).write_bytes(background(resolution))
    layout()
