"""Build the bundled emoji font from Twemoji Mozilla.

The app draws every emoji with this font so flags look the same on Windows,
where the system emoji font has no flags. Only the emoji listed in
assets/emoji/emoji.txt are kept: every flag and a globe come to about 180 KB.

Twemoji Mozilla is a COLRv0 font: the only color format NSH draws on Windows.

usage: python3 scripts/emoji_font.py path/to/Twemoji.Mozilla.ttf
Source: https://github.com/mozilla/twemoji-colr/releases (v0.7.0)
"""
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[1]
LIST = ROOT / "assets/emoji/emoji.txt"
OUT = ROOT / "assets/emoji/ClashLiteEmoji.ttf"
FAMILY = "Clash Lite Emoji"


def emoji():
    for line in LIST.read_text(encoding="utf-8").splitlines():
        value = line.split("#", 1)[0].strip()
        if value:
            yield value


def main(source):
    text = "".join(emoji())
    options = subset.Options()
    options.layout_features = ["*"]
    options.name_IDs = ["*"]
    options.notdef_outline = True
    options.drop_tables += ["FFTM"]
    font = TTFont(source)
    sub = subset.Subsetter(options)
    sub.populate(text=text)
    sub.subset(font)
    # A distinct family keeps an installed Twemoji from replacing the subset.
    for record in font["name"].names:
        if record.nameID in (1, 4, 16):
            record.string = FAMILY
        elif record.nameID == 6:
            record.string = FAMILY.replace(" ", "")
    font.save(OUT)
    missing = [e for e in emoji() if not all(ord(c) in font.getBestCmap() for c in e)]
    if missing:
        sys.exit(f"missing from the source font: {missing}")
    print(f"{OUT.relative_to(ROOT)}: {OUT.stat().st_size} bytes")


if __name__ == "__main__":
    main(sys.argv[1])
