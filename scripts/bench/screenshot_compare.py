"""Repeatable UI screenshot baseline comparison (stdlib only, no Pillow).

Compares two directories of PNGs by relative path: a baseline file missing
in the current set, an extra current file, a size mismatch, a decode error,
or a differing-pixel ratio above ``--max-diff-ratio`` all fail.  A pixel
differs when any channel differs by more than ``--tolerance`` (0-255), which
absorbs antialiasing jitter without hiding layout changes.

Platform limits: baselines are only comparable when captured the same way
(same platform, scale, fonts and rendering path; see ``screenshots.py``).
CI runners are headless, so CI verifies this comparison logic against
synthetic PNGs and does not capture real screens; real baselines must be
captured in a graphics session per platform and kept separate.
"""
import argparse
import shutil
import struct
import sys
import zlib
from pathlib import Path

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
_CHANNELS = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}


def decode_png(data):
    """Decode an 8-bit non-interlaced PNG to ``(width, height, RGBA bytes)``."""
    if data[:8] != PNG_SIGNATURE:
        raise ValueError("not a PNG")
    offset, idat, palette, trns = 8, bytearray(), [], b""
    width = height = bit_depth = color_type = interlace = None
    while offset + 12 <= len(data):
        length, kind = struct.unpack(">I4s", data[offset:offset + 8])
        chunk = data[offset + 8:offset + 8 + length]
        if len(chunk) != length:
            raise ValueError("truncated PNG chunk")
        offset += 12 + length
        if kind == b"IHDR":
            width, height, bit_depth, color_type, _, _, interlace = struct.unpack(
                ">IIBBBBB", chunk)
        elif kind == b"PLTE":
            palette = [tuple(chunk[i:i + 3]) for i in range(0, len(chunk), 3)]
        elif kind == b"tRNS":
            trns = chunk
        elif kind == b"IDAT":
            idat += chunk
        elif kind == b"IEND":
            break
    if width is None or bit_depth != 8:
        raise ValueError("only 8-bit PNGs are supported")
    if interlace != 0:
        raise ValueError("interlaced PNGs are not supported")
    channels = _CHANNELS.get(color_type)
    if channels is None:
        raise ValueError(f"unsupported PNG color type {color_type}")
    raw = zlib.decompress(bytes(idat))
    stride = width * channels
    if len(raw) < height * (stride + 1):
        raise ValueError("truncated PNG image data")
    rows, previous = [], bytearray(stride)
    pos = 0
    for _ in range(height):
        filter_type, row = raw[pos], bytearray(raw[pos + 1:pos + 1 + stride])
        pos += stride + 1
        if filter_type == 1:
            for i in range(channels, stride):
                row[i] = (row[i] + row[i - channels]) & 0xFF
        elif filter_type == 2:
            for i in range(stride):
                row[i] = (row[i] + previous[i]) & 0xFF
        elif filter_type == 3:
            for i in range(stride):
                left = row[i - channels] if i >= channels else 0
                row[i] = (row[i] + (left + previous[i]) // 2) & 0xFF
        elif filter_type == 4:
            for i in range(stride):
                a = row[i - channels] if i >= channels else 0
                b = previous[i]
                c = previous[i - channels] if i >= channels else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                predictor = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                row[i] = (row[i] + predictor) & 0xFF
        elif filter_type != 0:
            raise ValueError(f"unsupported PNG filter {filter_type}")
        rows.append(bytes(row))
        previous = row
    rgba = bytearray()
    for row in rows:
        if color_type == 6:
            rgba += row
        elif color_type == 2:
            for i in range(0, stride, 3):
                rgba += row[i:i + 3] + b"\xff"
        elif color_type == 0:
            for value in row:
                rgba += bytes((value, value, value, 255))
        elif color_type == 4:
            for i in range(0, stride, 2):
                rgba += bytes((row[i], row[i], row[i], row[i + 1]))
        else:  # palette
            for index in row:
                if index >= len(palette):
                    raise ValueError("palette index out of range")
                alpha = trns[index] if index < len(trns) else 255
                rgba += bytes((*palette[index], alpha))
    return width, height, bytes(rgba)


def diff_pixels(baseline, current, tolerance):
    """Return (differing pixel count, max channel difference)."""
    if len(baseline) != len(current):
        raise ValueError("RGBA buffers differ in length")
    differing = max_diff = 0
    for i in range(0, len(baseline), 4):
        pixel_max = max(abs(baseline[i + c] - current[i + c]) for c in range(4))
        max_diff = max(max_diff, pixel_max)
        differing += pixel_max > tolerance
    return differing, max_diff


def _png_files(root):
    return sorted(p.relative_to(root).as_posix()
                  for p in root.rglob("*.png") if p.is_file()) if root.is_dir() else []


def compare_dirs(baseline_dir, current_dir, tolerance=8, max_diff_ratio=0.001):
    """Compare two PNG trees; returns a list of per-file result dicts."""
    baseline_dir, current_dir = Path(baseline_dir), Path(current_dir)
    baseline = _png_files(baseline_dir)
    current = _png_files(current_dir)
    results = []
    for name in sorted(set(baseline) | set(current)):
        result = {"name": name, "status": "ok", "differing": 0,
                  "ratio": 0.0, "max_diff": 0, "size": None}
        if name not in current:
            result.update(status="missing-current")
        elif name not in baseline:
            result.update(status="missing-baseline")
        else:
            try:
                bw, bh, bp = decode_png((baseline_dir / name).read_bytes())
                cw, ch, cp = decode_png((current_dir / name).read_bytes())
            except (OSError, ValueError, zlib.error) as exc:
                result.update(status="decode-error", detail=str(exc))
            else:
                result["size"] = (bw, bh)
                if (bw, bh) != (cw, ch):
                    result.update(status="size-mismatch", current_size=(cw, ch))
                else:
                    differing, result["max_diff"] = diff_pixels(bp, cp, tolerance)
                    result["differing"] = differing
                    result["ratio"] = differing / (bw * bh) if bw and bh else 0.0
                    if result["ratio"] > max_diff_ratio:
                        result["status"] = "diff-exceeded"
        results.append(result)
    return results


def update_baseline(baseline_dir, current_dir):
    """Copy current PNGs over the baseline tree; returns copied names."""
    baseline_dir, current_dir = Path(baseline_dir), Path(current_dir)
    copied = []
    for name in _png_files(current_dir):
        dest, source = baseline_dir / name, current_dir / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, dest)
        copied.append(name)
    return copied


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("baseline", help="baseline PNG directory")
    parser.add_argument("current", help="current PNG directory")
    parser.add_argument("--tolerance", type=int, default=8,
                        help="per-channel difference ignored (0-255, default 8)")
    parser.add_argument("--max-diff-ratio", type=float, default=0.001,
                        help="max differing-pixel ratio allowed (default 0.001)")
    parser.add_argument("--update", action="store_true",
                        help="copy current PNGs into the baseline instead of comparing")
    args = parser.parse_args(argv)
    if not 0 <= args.tolerance <= 255 or not 0.0 <= args.max_diff_ratio <= 1.0:
        parser.error("--tolerance must be 0..255 and --max-diff-ratio 0..1")
    if args.update:
        updated = update_baseline(args.baseline, args.current)
        if not updated:
            print("FAIL no PNG screenshots found to update", file=sys.stderr)
            return 1
        for name in updated:
            print(f"UPDATED {name}")
        return 0
    results = compare_dirs(args.baseline, args.current,
                           args.tolerance, args.max_diff_ratio)
    if not results:
        print("FAIL no PNG screenshots found in either directory",
              file=sys.stderr)
        return 1
    failed = 0
    for r in results:
        if r["status"] == "ok":
            print(f"OK {r['name']} differing={r['differing']} "
                  f"ratio={r['ratio']:.6f} max_diff={r['max_diff']}")
        else:
            failed += 1
            print(f"FAIL {r['name']}: {r['status']} differing={r['differing']} "
                  f"ratio={r['ratio']:.6f} max_diff={r['max_diff']}"
                  + (f" size={r['size']} current_size={r.get('current_size')}"
                     if r["status"] == "size-mismatch" else "")
                  + (f" ({r.get('detail')})" if r.get("detail") else ""))
    print(f"{len(results) - failed}/{len(results)} screenshots match "
          f"(tolerance={args.tolerance}, max_diff_ratio={args.max_diff_ratio})")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
