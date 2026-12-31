"""Rebuild the offline star globe from Natural Earth 1:110m Land (public domain).

Source: https://www.naturalearthdata.com/downloads/110m-physical-vectors/110m-land/
Usage: python android/tools/earth.py path/to/ne_110m_land.zip
The APK reads only the small, precomputed sphere mesh. No network or GIS library.
"""
import hashlib
import math
import struct
import sys
import zipfile
from pathlib import Path

SOURCE_SHA = "1926c621afd6ac67c3f36639bb1236134a48d82226dc675d3e3df53d02d2a3de"
DEST = Path(__file__).resolve().parents[1] / "app/src/main/res/raw/earth_points.bin"


def outlines(data):
    offset = 100
    while offset < len(data):
        size = struct.unpack_from(">I", data, offset + 4)[0] * 2
        pos = offset + 8
        offset = pos + size
        assert struct.unpack_from("<I", data, pos)[0] == 5
        parts, points = struct.unpack_from("<II", data, pos + 36)
        indices = (*struct.unpack_from(f"<{parts}I", data, pos + 44), points)
        start = pos + 44 + parts * 4
        for a, b in zip(indices, indices[1:]):
            yield list(struct.iter_unpack("<dd", data[start + a * 16:start + b * 16]))


def stars(rings):
    # A low-discrepancy spiral keeps the density constant towards the poles.
    edges = [(a, b, c, d) for ring in rings for (a, b), (c, d) in zip(ring, ring[1:])]
    for i in range(8200):
        y = math.degrees(math.asin(1 - (2 * i + 1) / 8200))
        x = (i * 137.50776405) % 360 - 180
        if sum(x < a + (y - b) * (c - a) / (d - b)
               for a, b, c, d in edges if (b <= y) != (d <= y)) % 2:
            yield x, y


def encode(points):
    data = bytearray(struct.pack(">H", len(points)))
    for lon, lat in points:
        x, y = math.radians(lon), math.radians(lat)
        p = math.cos(y) * math.sin(x), math.sin(y), math.cos(y) * math.cos(x)
        data.extend(struct.pack(">hhh", *(round(t * 32767) for t in p)))
    return data


def build(source):
    if hashlib.sha256(source.read_bytes()).hexdigest() != SOURCE_SHA:
        raise ValueError("Unexpected Natural Earth Land archive")
    with zipfile.ZipFile(source) as z:
        rings = list(outlines(z.read("ne_110m_land.shp")))
    points = list(stars(rings))
    data = struct.pack(">H", len(rings)) + b"".join(map(encode, rings)) + encode(points)
    DEST.parent.mkdir(parents=True, exist_ok=True)
    DEST.write_bytes(data)
    print(len(rings), "coastlines,", len(points), "stars,", len(data), "bytes")


if __name__ == "__main__":
    build(Path(sys.argv[1]))
