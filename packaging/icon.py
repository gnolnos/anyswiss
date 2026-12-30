"""Draws the app's mark (the same pennant as `look::icon`) into casak.png and casak.ico.
Run by hand after changing the mark: python packaging/icon.py"""
import math
import pathlib
import struct
import zlib


def pixels(size):
    rows = bytearray()
    for y in range(size):
        rows.append(0)
        for x in range(size):
            total, hits = [0.0] * 3, 0
            for dx, dy in ((0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)):
                u, v = (x + dx) / size, (y + dy) / size
                cx, cy = min(max(u, 0.2), 0.8), min(max(v, 0.2), 0.8)
                if math.hypot(u - cx, v - cy) > 0.2:
                    continue
                if u >= 0.35 and 0.19 <= v <= 0.61 and (u - 0.35) / 0.48 <= 1 - abs((v - 0.40) / 0.21):
                    c = (92, 191, 144)
                elif 0.27 <= u < 0.35 and 0.17 <= v < 0.85:
                    c = (227, 235, 240)
                else:
                    c = (21, 58, 78)
                total = [a + b for a, b in zip(total, c)]
                hits += 1
            rows += bytes([int(t / max(hits, 1)) for t in total] + [int(hits * 63.75)])
    return bytes(rows)


def png(size):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    head = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    body = zlib.compress(pixels(size), 9)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", body) + chunk(b"IEND", b"")


here = pathlib.Path(__file__).parent
(here / "casak.png").write_bytes(png(512))
images = [(s, png(s)) for s in (16, 24, 32, 48, 64, 256)]
out, at = struct.pack("<HHH", 0, 1, len(images)), 6 + 16 * len(images)
for s, data in images:
    out += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), at)
    at += len(data)
(here / "casak.ico").write_bytes(out + b"".join(d for _, d in images))
