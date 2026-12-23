"""Build the bilingual README tables and memory charts using Python 3.9+."""
import argparse
import csv
from html import escape
from pathlib import Path
from statistics import median

DOCS = Path(__file__).resolve().parents[1] / "docs"
MAC_DATE = "2026-12-23"
MAC_VERSION = "0.6.0-beta.3"
# Windows observations from the website snapshot linked in the benchmark notes.
WINDOWS = (
    ("Clash Lite", 59.9, 25.2, 26.1),
    ("Clash Verge", 317.1, 286.0, 47.5),
    ("FlClash", 465.5, 458.6, None),
)

STYLE = """<style>
text{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC","Microsoft YaHei",sans-serif;font-variant-numeric:tabular-nums;fill:#1f2328}
.panel{fill:#fff;stroke:#d1d9e0}.head{fill:#f6f8fa}.rule{fill:#d8dee4}
.muted{fill:#59636e}.accent{fill:#0969da}.track{fill:#eaeef2}.bar{fill:#218bff}.other{fill:#8c9bab}
@media(prefers-color-scheme:dark){
text{fill:#e6edf3}.panel{fill:#0d1117;stroke:#30363d}.head{fill:#161b22}.rule{fill:#30363d}
.muted{fill:#9da7b3}.accent{fill:#58a6ff}.track{fill:#212830}.bar{fill:#4493f8}.other{fill:#768390}}
</style>"""


def mac_totals():
    with (DOCS / "benchmarks" / MAC_DATE / "samples.csv").open(encoding="utf-8") as file:
        rows = list(csv.DictReader(file))
    if len(rows) != 24:
        raise ValueError("Expected 24 samples")
    for phase in ("open", "tray"):
        group = [r for r in rows if r["phase"] == phase]
        if sorted(int(r["sample"]) for r in group) != list(range(1, 13)):
            raise ValueError(f"Incomplete sample sequence for {phase}")
        totals = []
        for row in group:
            total = sum(int(row[k]) for k in ("window_bytes", "tray_bytes", "concord_bytes"))
            if total != int(row["total_bytes"]):
                raise ValueError(f"Inconsistent total in {phase} sample {row['sample']}")
            totals.append(total)
        yield median(totals) / 2**20


def label(x, y, value, size=15, color="", weight=400, anchor="start"):
    return (f'<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" '
            f'text-anchor="{anchor}" class="{color}">{escape(value)}</text>')


def rect(x, y, width, height, color, radius=0):
    return (f'<rect x="{x}" y="{y}" width="{width}" height="{height}" '
            f'rx="{radius}" class="{color}"/>')


def panel(title, height, header, content, width=840):
    return "\n".join([
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img">',
        f"<title>{escape(title)}</title>", STYLE,
        rect(0.5, 0.5, width - 1, height - 1, "panel", 9),
        rect(1, 1, width - 2, header, "head", 8),
        rect(1, header - 8, width - 2, 9, "head"),
        rect(1, header, width - 2, 1, "rule"),
        *content, "</svg>", "",
    ])


def table(title, rows, notes=(), compact=False):
    if compact:
        # On phones the first column becomes a heading for each record.
        cells = [label(14, 26, title, 15, weight=600)]
        y = 40
        for row in rows[1:]:
            cells.append(label(14, y + 23, row[0], 14, weight=600))
            for name, value in zip(rows[0][1:], row[1:]):
                y += 20
                cells.extend([label(14, y + 24, name, 13, "muted"),
                              label(346, y + 24, value, 13, anchor="end")])
            y += 37
            cells.append(rect(14, y, 332, 1, "rule"))
        if not notes:
            cells.pop()
        for note in notes:
            for line in note.split("|"):
                y += 17
                cells.append(label(14, y + 5, line, 11, "muted"))
        return panel(title, y + (18 if notes else 0), 40, cells, 360)
    cells = []
    for i, row in enumerate(rows):
        y = 44 * i
        if i > 1:
            cells.append(rect(1, y, 838, 1, "rule"))
        for j, (x, text) in enumerate(zip((20, 217, 432, 610), row)):
            cells.append(label(x, y + 28, text, 15, "muted" if not i else "",
                               600 if not i or not j else 400))
    height = len(rows) * 44
    if notes:
        cells.append(rect(1, height, 838, 1, "rule"))
        for i, note in enumerate(notes):
            cells.append(label(20, height + 24 + i * 19, note, 13, "muted"))
        height += 18 + len(notes) * 19
    return panel(title, height, 44, cells)


def bar(x, y, width, value, limit, highlight=True):
    if not 0 <= value <= limit:
        raise ValueError("Adjust the common scale for this chart")
    return [rect(x, y, width, 7, "track", 3.5),
            rect(x, y, round(width * value / limit, 2), 7, "bar" if highlight else "other", 3.5)]


def graphics(lang, compact):
    def tr(zh, en):
        return zh if lang == "zh" else en

    yield "packages", table(tr("安装包", "Packages"), [
        tr(("系统", "架构", "安装包", "便携版"), ("System", "Architecture", "Installer", "Portable")),
        ("Windows 10 / 11", "x64", "EXE", "ZIP"),
        ("Windows 11", "ARM64", "EXE", "ZIP"),
        ("macOS 13+", tr("Apple 芯片 / Intel", "Apple silicon / Intel"), "DMG", "—"),
        ("Linux", "x64 / ARM64", "DEB · RPM", "AppImage · TAR.GZ · ZIP"),
    ], compact=compact)
    yes, auth, exp = tr("支持", "Supported"), tr("首次授权", "Authorize once"), tr("实验性", "Experimental")
    yield "support", table(tr("平台支持", "Platform support"), [
        (tr("功能", "Feature"), "Windows", "macOS", "Linux"),
        (tr("系统代理", "System proxy"), yes, auth, "GNOME / KDE ¹"),
        ("TUN", tr("管理员权限", "Administrator"), auth, "pkexec ²"),
        (tr("局域网连接", "LAN access"), yes, tr("不支持", "Unavailable"), yes),
        (tr("全局快捷键", "Global shortcuts"), exp, exp, tr("桌面门户 ²", "Desktop portal ²")),
        (tr("开机自启与托盘", "Autostart and tray"), yes, tr("支持（菜单栏）", "Yes (menu bar)"), yes),
    ], [
        tr("¹ 其他 Linux 桌面可通过 GNOME 代理设置接管，|属实验性支持。",
           "¹ Other Linux desktops can try GNOME proxy settings |(experimental)."),
        tr("² Linux 的 TUN 和全局快捷键均为实验性功能。|首次启用 TUN 需授权。",
           "² Linux TUN and global shortcuts are experimental. |TUN requires initial authorization."),
    ], compact=compact)

    if compact:
        yield from compact_memory(tr)
        return

    mac = [label(20, 30, tr("macOS（含内核）", "macOS (incl. core)"), 18, weight=600),
           label(820, 29, f"Clash Lite {MAC_VERSION}  ·  {MAC_DATE}  ·  MiB", 14, "muted", anchor="end")]
    names = tr(("打开界面", "仅菜单栏"), ("Window open", "Menu bar only"))
    for y, name, value in zip((80, 122), names, mac_totals()):
        mac.append(label(20, y, name, weight=500))
        mac.extend(bar(217, y - 9, 496, value, 60))
        mac.append(label(820, y, f"{value:.1f}", 18, "accent", 600, "end"))
    mac.extend([rect(1, 142, 838, 1, "rule"), label(20, 166, tr(
        "Apple M4 · 16 GiB · 12 个模拟节点，代理空闲。每秒记录应用与内核的物理内存占用，取 12 次合计的中位数。",
        "Apple M4 · 16 GiB · 12 synthetic nodes, idle. Median of 12 combined app and core footprints sampled at 1 Hz."
    ), 13, "muted")])
    yield "macos", panel("macOS · Physical footprint", 182, 46, mac)

    win = [label(20, 30, tr("Windows（含内核）", "Windows (incl. core)"), 18, weight=600),
           label(820, 29, tr("历史数据", "Historical data") + "  ·  2026-12-22  ·  MB", 14, "muted", anchor="end")]
    columns = (20, 217, 432, 610)
    names = tr(("客户端", "打开界面", "普通托盘", "轻量模式"), ("Client", "Window open", "In tray", "Lightweight"))
    for x, name in zip(columns, names):
        win.append(label(x, 76, name, 14, "muted", 500))
    for i, (client, *values) in enumerate(WINDOWS):
        y = 90 + i * 56
        color = "accent" if i == 0 else ""
        win.append(rect(1, y, 838, 1, "rule"))
        win.append(label(20, y + 33, client, 15, color, 600))
        for x, value in zip(columns[1:], values):
            if value is None:
                win.append(label(x, y + 33, tr("无此模式", "Unavailable"), 14, "muted"))
            else:
                win.append(label(x, y + 24, f"{value:.1f}", 16, color, 600))
                win.extend(bar(x, y + 34, 164, value, 500, i == 0))
    win.extend([rect(1, 258, 838, 1, "rule"), label(20, 282, tr(
        "应用与内核的专用工作集合计。轻量模式及 FlClash 为单次读数，负载不同，仅供参考。与 macOS 统计口径不同。",
        "App + core private working set. Single readings for lightweight mode and FlClash. Workloads differ. Not comparable to macOS."
    ), 13, "muted")])
    yield "windows", panel("Windows · Private working set", 298, 46, win)


def compact_memory(tr):
    mac = [label(14, 26, tr("macOS（含内核）", "macOS (incl. core)"), 16, weight=600),
           label(346, 26, f"{MAC_DATE}  ·  MiB", 12, "muted", anchor="end")]
    names = tr(("打开界面", "仅菜单栏"), ("Window open", "Menu bar only"))
    for y, name, value in zip((70, 104), names, mac_totals()):
        mac.append(label(14, y, name, 13))
        mac.extend(bar(118, y - 8, 166, value, 60))
        mac.append(label(346, y, f"{value:.1f}", 15, "accent", 600, "end"))
    mac.extend([rect(14, 120, 332, 1, "rule"),
                label(14, 140, f"Clash Lite {MAC_VERSION} · Apple M4 · 16 GiB", 11, "muted"),
                label(14, 157, tr("12 个模拟节点，代理空闲。每秒合计应用与内核的",
                                  "12 idle nodes. Median of 12 app + core footprints"), 11, "muted"),
                label(14, 174, tr("物理内存占用，取 12 次合计的中位数。", "sampled at one-second intervals."), 11, "muted")])
    yield "macos", panel("macOS", 188, 40, mac, 360)

    win = [label(14, 26, tr("Windows（含内核）", "Windows (incl. core)"), 16, weight=600),
           label(346, 26, "2026-12-22  ·  MB", 12, "muted", anchor="end")]
    names = tr(("打开界面", "普通托盘", "轻量模式"), ("Open", "In tray", "Lightweight"))
    for x, name in zip((14, 129, 244), names):
        win.append(label(x, 64, name, 12, "muted"))
    for i, (client, *values) in enumerate(WINDOWS):
        y = 76 + i * 80
        color = "accent" if not i else ""
        win.extend([rect(14, y, 332, 1, "rule"), label(14, y + 22, client, 14, color, 600)])
        for x, value in zip((14, 129, 244), values):
            if value is None:
                win.append(label(x, y + 45, tr("无此模式", "Unavailable"), 12, "muted"))
            else:
                win.append(label(x, y + 45, f"{value:.1f}", 14, color, 500))
                win.extend(bar(x, y + 56, 98, value, 500, i == 0))
    win.extend([rect(14, 316, 332, 1, "rule"),
                label(14, 337, tr("历史数据 · 应用与内核的专用工作集合计。",
                                  "Historical private working set (app + core). Single"), 11, "muted"),
                label(14, 354, tr("轻量模式和 FlClash 为单次读数，各客户端负载不同。",
                                  "readings for lightweight mode and FlClash. Workloads"), 11, "muted"),
                label(14, 371, tr("与 macOS 统计口径不同。", "differ. Not comparable to macOS."), 11, "muted")])
    yield "windows", panel("Windows", 386, 40, win, 360)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Report stale files without writing")
    args = parser.parse_args()
    stale = []
    for lang in ("zh", "en"):
        for compact in (False, True):
            for name, svg in graphics(lang, compact):
                suffix = "-mobile" if compact else ""
                path = DOCS / "readme" / f"{name}-{lang}{suffix}.svg"
                if args.check:
                    if not path.exists() or path.read_text(encoding="utf-8") != svg:
                        stale.append(path.name)
                else:
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(svg.encode("utf-8"))
    if stale:
        parser.error("Regenerate README assets: " + ", ".join(stale))


if __name__ == "__main__":
    main()
