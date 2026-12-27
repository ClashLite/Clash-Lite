"""Synthetic-PNG regressions for the screenshot baseline comparison."""
import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent / "bench"))
import screenshot_compare as sc


def write_png(path, width, height, pixels, color_type=6):
    """Write an unfiltered 8-bit PNG; pixels is a flat bytes-like."""
    channels = {0: 1, 2: 3, 6: 4}[color_type]
    raw = bytearray()
    stride = width * channels
    for y in range(height):
        raw.append(0)
        raw += pixels[y * stride:(y + 1) * stride]
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data \
            + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    ihdr = struct.pack(">IIBBBBB", width, height, 8, color_type, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) \
        + chunk(b"IDAT", zlib.compress(bytes(raw))) + chunk(b"IEND", b"")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(png)
    return path


def solid(rgba_list):
    return b"".join(bytes(p) for p in rgba_list)


class CompareTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.base = Path(self.tmp.name) / "base"
        self.current = Path(self.tmp.name) / "current"
        self.pixels = solid([(10, 20, 30, 255)] * 4)  # 2x2

    def pair(self, base_pixels=None, current_pixels=None, name="a.png", **kw):
        write_png(self.base / name, kw.get("bw", 2), kw.get("bh", 2),
                  base_pixels if base_pixels is not None else self.pixels,
                  kw.get("btype", 6))
        write_png(self.current / name, kw.get("cw", 2), kw.get("ch", 2),
                  current_pixels if current_pixels is not None else self.pixels,
                  kw.get("ctype", 6))

    def statuses(self, **kw):
        return {r["name"]: r["status"]
                for r in sc.compare_dirs(self.base, self.current, **kw)}

    def test_identical_and_rgb_rgba_equivalent_pass(self):
        self.pair()
        self.assertEqual(self.statuses(), {"a.png": "ok"})
        rgb = bytes([10, 20, 30] * 4)
        self.pair(current_pixels=rgb, ctype=2)
        self.assertEqual(self.statuses(), {"a.png": "ok"})

    def test_missing_and_extra_files_fail(self):
        self.pair()
        (self.current / "a.png").unlink()
        write_png(self.current / "b.png", 1, 1, solid([(0, 0, 0, 255)]))
        self.assertEqual(self.statuses(),
                         {"a.png": "missing-current", "b.png": "missing-baseline"})

    def test_size_mismatch_fails(self):
        self.pair(cw=3, ch=2,
                  current_pixels=bytes([10, 20, 30, 255] * 6))
        result = sc.compare_dirs(self.base, self.current)
        self.assertEqual(result[0]["status"], "size-mismatch")
        self.assertEqual((result[0]["size"], result[0]["current_size"]),
                         ((2, 2), (3, 2)))

    def test_tolerance_and_ratio_threshold(self):
        nearly = solid([(14, 20, 30, 255)] + [(10, 20, 30, 255)] * 3)
        self.pair(current_pixels=nearly)
        self.assertEqual(self.statuses(tolerance=8, max_diff_ratio=0.0),
                         {"a.png": "ok"})
        changed = solid([(250, 20, 30, 255)] + [(10, 20, 30, 255)] * 3)
        self.pair(current_pixels=changed)
        self.assertEqual(self.statuses(tolerance=8, max_diff_ratio=0.1),
                         {"a.png": "diff-exceeded"})
        self.assertEqual(self.statuses(tolerance=8, max_diff_ratio=0.25),
                         {"a.png": "ok"})

    def test_corrupt_png_is_decode_error_not_crash(self):
        self.pair()
        (self.current / "a.png").write_bytes(b"not a png")
        self.assertEqual(self.statuses(), {"a.png": "decode-error"})

    def test_update_then_compare_passes(self):
        self.pair(current_pixels=solid([(1, 2, 3, 255)] * 4))
        # First compare fails on pixels; update accepts current as baseline.
        self.assertEqual(self.statuses(max_diff_ratio=0.0), {"a.png": "diff-exceeded"})
        self.assertEqual(sc.update_baseline(self.base, self.current), ["a.png"])
        self.assertEqual(self.statuses(max_diff_ratio=0.0), {"a.png": "ok"})

    def test_main_exit_codes(self):
        self.pair()
        self.assertEqual(sc.main([str(self.base), str(self.current)]), 0)
        (self.current / "a.png").unlink()
        self.assertEqual(sc.main([str(self.base), str(self.current)]), 1)

    def test_empty_directories_fail_instead_of_passing(self):
        self.assertEqual(sc.main([str(self.base), str(self.current)]), 1)
        self.assertEqual(
            sc.main([str(self.base), str(self.current), "--update"]), 1
        )


class DecodeTests(unittest.TestCase):
    def test_unfiltered_roundtrip(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = write_png(Path(tmp) / "x.png", 2, 1, solid([(1, 2, 3, 4), (5, 6, 7, 8)]))
            self.assertEqual(sc.decode_png(path.read_bytes()),
                             (2, 1, solid([(1, 2, 3, 4), (5, 6, 7, 8)])))

    def test_sub_and_up_filtered_rows(self):
        def chunk(kind, data):
            return struct.pack(">I", len(data)) + kind + data \
                + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
        row0 = solid([(10, 10, 10, 255), (20, 20, 20, 255)])
        row1 = solid([(15, 15, 15, 255), (30, 30, 30, 255)])
        # row0 with Sub, row1 with Up.
        up = bytes((a - b) & 0xFF for a, b in zip(row1, row0))
        raw = b"\x01" + bytes([a - b for a, b in zip(row0[:4], [0] * 4)]) \
            + bytes((a - b) & 0xFF for a, b in zip(row0[4:], row0[:4])) \
            + b"\x02" + up
        png = b"\x89PNG\r\n\x1a\n" \
            + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 6, 0, 0, 0)) \
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
        self.assertEqual(sc.decode_png(png), (2, 2, row0 + row1))


if __name__ == "__main__":
    unittest.main()
