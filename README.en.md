<p align="center"><a href="README.md">简体中文</a> · <strong>English</strong></p>

<h1 align="center"><img src="assets/icon.png" width="36" alt=""> Clash Lite</h1>

<p align="center">A lightweight desktop proxy client. Close the window to free UI memory while the proxy keeps running.</p>

## Preview

![Clash Lite dashboard with a sample profile and simulated traffic](docs/preview.jpg)

## Download

**[v0.2.6 · Release notes](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/tag/v0.2.6)** · [SHA-256](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/SHA256SUMS.txt)

| Platform | Installer | Portable |
| --- | --- | --- |
| Windows 10 / 11 x64 | [EXE](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-windows-x64-setup.exe) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-windows-x64.zip) |
| macOS Apple Silicon | [DMG](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.dmg) · [PKG](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.pkg) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.zip) |
| Linux x64 | [DEB](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.deb) · [RPM](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.rpm) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.zip) · [TAR.GZ](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.tar.gz) |

All packages include Concord and GeoData. Extract ZIP files in full. The Windows installer is unsigned and the macOS app is not notarized.

Import a URL or local file under 订阅 (Subscriptions). On Windows, Clash Lite tries to enable the system proxy by default. You can turn this off in Settings. System proxy and TUN controls are currently Windows-only.

## Performance

With the same subscription, Clash Lite used about **94%** less memory in the tray than FlClash and **92%** less than Clash Verge.

| Client | Window open | Tray | Median single-stream loopback throughput |
| --- | ---: | ---: | ---: |
| **Clash Lite 0.2.0** | **73.05 MiB** | **23.78 MiB** | **103.44 MiB/s** |
| FlClash 0.9.6 | 397.68 MiB | 395.28 MiB | 90.10 MiB/s |
| Clash Verge 2.6.0 | 309.76 MiB | 295.09 MiB | 63.83 MiB/s |

16 Dec 2026 · Windows 11 x64 · Core Ultra X7 358H · 32 GB RAM. [Memory](docs/benchmarks/2026-12-16/) is the mean private working set of each process tree before tuning, with Verge lightweight mode off. The separate [loopback test](docs/benchmarks/2026-12-16/retest/) used HighQoS for Lite and standalone bundled cores for the others. It does not measure internet speed.

## Build and test

Install Rust, Python 3.9+ and [platform dependencies](docs/GUIDE.md#构建与启动). Run these commands from the repository root. Use `python3` on macOS and Linux.

```sh
python scripts/package.py
cargo test --locked
```

Find the ZIP under `target/`. Run `cargo dev` for development.

[Guide](docs/GUIDE.md) · [Architecture and UI](docs/ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) · [Noncommercial license](LICENSE)
