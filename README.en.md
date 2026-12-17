<p align="center"><a href="README.md">简体中文</a> · <strong>English</strong></p>

<h1 align="center"><img src="assets/icon.png" width="36" alt=""> Clash Lite</h1>

<p align="center">A lightweight desktop proxy client. Close the window to free UI memory while the proxy keeps running.</p>

## Preview

![Clash Lite dashboard with a sample profile and simulated traffic](docs/preview.jpg)

## Download

Choose a ZIP from **[GitHub Releases](https://github.com/ershisiqiaomingyue/Clash-Lite/releases)** and extract the entire archive. Each package includes Concord and GeoData.

| Platform | Download v0.2.1 | Launch |
| --- | --- | --- |
| Windows x64 | [windows-x64.zip](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.1/ClashLite-0.2.1-windows-x64.zip) | `clashlite.exe` |
| macOS Apple Silicon | [macos-arm64.zip](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.1/ClashLite-0.2.1-macos-arm64.zip) | `Clash Lite.app` (not notarized) |
| Linux x64 | [linux-x64.zip](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.1/ClashLite-0.2.1-linux-x64.zip) | `./clashlite` (requires GTK 3 and AppIndicator) |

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
