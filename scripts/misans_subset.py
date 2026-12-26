"""Build a compact GB2312 Level-1 + proxy-domain subset of MiSans VF.

Keeps the variable weight axis (`gvar`/`fvar`/`STAT`) intact so typography
weights remain identical while dropping ~24k unused rare CJK glyphs.
"""
import argparse
import hashlib
from pathlib import Path
import tempfile

ROOT = Path(__file__).resolve().parents[1]

# Traditional Chinese characters frequently seen in node names, regions,
# carrier labels, and proxy UI data that fall outside GB2312 Level 1.
PROXY_EXTRA_CHARS = (
    "臺台灣港澳門韓國亞歐美英法德俄義奧荷瑞丹挪芬波捷匈羅烏希土印泰越馬新菲緬柬老孟"
    "巴尼埃肯南剛贊津摩利阿智秘哥委古墨加澳紐廣東華北西南中京阪橫濱埼岡神戶沖繩九州"
    "福長野京都桃園竹苗臺北新北臺中臺南高雄屏東宜花蓮東澎金馬線路專節點遊流媒體寬家商"
    "動漫機房住宅直連轉發代高防低延遲無限流量穩快優測速試網絡絡開關設置更訊資額期餘"
    "權隱私保護診斷修復複製導入導出編輯刪除選擇全部排序篩選搜查日誌紀錄錯誤警告啟動停止"
    "重啟更新版本下載上傳安裝卸載系統協議加密端口粵滬蘇浙閩魯川渝陝甘青寧藏蒙疆瓊"
    "規則組態數據檢測連接類型備份應用這個與為們時實際區域環境負載均衡總覽詳情"
    "•••·…—–•×÷±°§№™©®✓✗★☆●○◆◇■□▲△▼▽←↑→↓↔↗↘↙↖¥€£¢₹₽₩"
)


def _gb2312_level1_and_symbols():
    chars = set()
    # 0xA1..=0xA9: punctuation/symbols/digits/kana/cyrillic/greek;
    # 0xB0..=0xD7: GB2312 Level-1 simplified Chinese characters (3,755).
    for b1 in (*range(0xA1, 0xAA), *range(0xB0, 0xD8)):
        for b2 in range(0xA1, 0xFF):
            try:
                chars.add(bytes([b1, b2]).decode("gb2312"))
            except UnicodeDecodeError:
                pass
    return chars


def _repo_chars(root=ROOT):
    root = Path(root)
    chars = set()
    paths = [root / "assets/regions.txt", root / "ChangeLog.md"]
    if (root / "locales").is_dir():
        paths.extend((root / "locales").rglob("*.json"))
    if (root / "src").is_dir():
        paths.extend((root / "src").rglob("*.rs"))
    for path in paths:
        if path.is_file():
            chars.update(path.read_text(encoding="utf-8", errors="ignore"))
    return chars


def collect_charset(root=ROOT):
    """Return sorted unique characters for the bundled MiSans VF subset."""
    chars = set()
    for start, end in (
        (0x0020, 0x007F),  # Basic ASCII
        (0x00A0, 0x0100),  # Latin-1 Supplement
        (0x2000, 0x2070),  # General punctuation & spaces
        (0x2190, 0x21A0),  # Arrows
        (0x3000, 0x3040),  # CJK symbols and punctuation
        (0x3040, 0x30A0),  # Hiragana (common in JP node names)
        (0x30A0, 0x3100),  # Katakana (common in JP node names)
        (0xFF00, 0xFF60),  # Fullwidth forms
    ):
        chars.update(chr(code) for code in range(start, end))
    chars.update(_gb2312_level1_and_symbols())
    chars.update(PROXY_EXTRA_CHARS)
    chars.update(_repo_chars(root))
    return "".join(sorted(ch for ch in chars if ord(ch) >= 0x20))


def charset_sha256(charset):
    return hashlib.sha256(charset.encode("utf-8")).hexdigest()


def subset_misans(source_path, dest_path, *, root=ROOT):
    """Subset `source_path` into `dest_path` using fontTools, preserving VF axes."""
    try:
        from fontTools import subset
        from fontTools.ttLib import TTFont
    except ImportError as exc:
        raise RuntimeError(
            "fontTools is required to subset MiSansVF.ttf. "
            "Install it with `python3 -m pip install fonttools`."
        ) from exc

    source_path = Path(source_path)
    dest_path = Path(dest_path)
    dest_path.parent.mkdir(parents=True, exist_ok=True)
    text = collect_charset(root)

    font = TTFont(source_path)
    options = subset.Options()
    options.layout_features = ["*"]
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    options.name_legacy = True
    options.drop_tables += ["vmtx", "vhea"]
    subsetter = subset.Subsetter(options=options)
    subsetter.populate(text=text)
    subsetter.subset(font)

    with tempfile.NamedTemporaryFile(dir=dest_path.parent, suffix=".ttf", delete=False) as tmp:
        staged = Path(tmp.name)
    try:
        font.save(staged)
        orig_size = source_path.stat().st_size
        out_size = staged.stat().st_size
        if out_size == 0 or out_size >= orig_size:
            raise ValueError(f"Unexpected subset size: {out_size} bytes (source {orig_size})")
        staged.replace(dest_path)
    finally:
        if staged.exists():
            staged.unlink()
    return dest_path, font["maxp"].numGlyphs, charset_sha256(text)


def main():
    parser = argparse.ArgumentParser(description="Subset MiSansVF.ttf to GB2312 L1 + proxy charset.")
    parser.add_argument("source", type=Path, help="Path to the full verified MiSansVF.ttf.")
    parser.add_argument("dest", type=Path, help="Output path for the subsetted MiSansVF.ttf.")
    args = parser.parse_args()
    dest, glyphs, digest = subset_misans(args.source, args.dest)
    print(f"{dest}: {dest.stat().st_size} bytes ({glyphs} glyphs, charset {digest[:12]})")


if __name__ == "__main__":
    main()
