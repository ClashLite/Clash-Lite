<p align="center"><a href="README.md">简体中文</a> · <strong>English</strong></p>

<h1 align="center">
  <img src="assets/icon.png" width="80" alt=""><br>
  Clash Lite
</h1>

<p align="center">
  A lightweight desktop proxy client.<br>
  Close the window and the UI process exits. The proxy in the tray keeps forwarding.
</p>

<p align="center">
  <a href="https://github.com/ershisiqiaomingyue/Clash-Lite/releases/tag/v0.2.6"><strong>Download v0.2.6</strong></a>
  &nbsp;·&nbsp;
  <a href="docs/GUIDE.md">Guide</a>
  &nbsp;·&nbsp;
  <a href="docs/ARCHITECTURE.md">Architecture</a>
  &nbsp;·&nbsp;
  <a href="#qq-group">QQ Group</a>
  &nbsp;·&nbsp;
  <a href="LICENSE">Noncommercial license</a>
</p>

<p align="center">
  <img src="docs/preview.jpg" width="840" alt="Dark dashboard: rule mode running, system proxy on, sample profile Daily.yaml and simulated traffic">
</p>

## Why it stays light

The panel, tray, and core are separate. A [GPUI](https://gpui.rs/) window starts only while you are looking at the UI. Closing it exits that renderer. A Rust tray host keeps managing subscriptions, recovery, and the [Concord](https://github.com/concord-net/concord) child process. Application traffic is forwarded by Concord directly.

| After you close the window | When you open it again | Where config lives |
| --- | --- | --- |
| The tray and Concord keep running, and established flows continue | Click the tray or launch the app again. The host hands the current state to a new panel | Subscriptions, preferences, and snapshots stay in the local data directory, in plaintext. Do not share that directory |

System proxy and TUN controls exist on Windows only. macOS and Linux packages include the tray and panel; desktop interaction there has not been fully verified yet.

## Download

**[v0.2.6 · Release notes](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/tag/v0.2.6)** · [SHA-256](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/SHA256SUMS.txt)

| Platform | Installer | Portable |
| --- | --- | --- |
| Windows 10 / 11 x64 | [EXE](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-windows-x64-setup.exe) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-windows-x64.zip) |
| macOS Apple Silicon | [DMG](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.dmg) · [PKG](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.pkg) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.zip) |
| Linux x64 | [DEB](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.deb) · [RPM](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.rpm) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.zip) · [TAR.GZ](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.tar.gz) |

Packages include Concord and GeoData. Extract ZIP archives in full before running them. The Windows installer is unsigned, and the macOS app is not notarized by Apple. The Source code asset GitHub attaches automatically is a source archive.

Quit the previous build from the tray before upgrading. Closing the window releases the UI.

## Start here

1. Install, or extract a portable archive into a new folder and launch it.
2. Under 订阅 (Subscriptions), import a URL or a local Clash YAML file. The file must be UTF-8 and at most 8 MiB.
3. With a usable profile, the core starts on its own. On Windows, Clash Lite tries to enable the system proxy. Turn that off under Settings → local proxy. TUN is manual and requires an elevated process.

Right-click the tray to change outbound mode, profile, or network takeover, or to quit. Settings can check for updates; a download continues after the panel closes.

Sidebar:

| Page | What it does |
| --- | --- |
| Home | Core status, listen address, takeover switches, and the last 60 traffic samples |
| Proxies | Rule, global, or direct mode. Expand groups, search, test latency, and select a node |
| Subscriptions | A local file or an HTTP(S) URL. A profile is replaced only after it validates. Each one can refresh on its own interval |
| Connections | Live flows with process, target, matched rule, and rate. Details are fetched only while this page is visible |
| Rules | Send a process name direct or through a proxy group. Overrides stay with that profile across refreshes |
| Logs / Tests | App events for this panel session, plus reachability checks for a few sites |
| Settings | Theme, default page, mixed port, system proxy on launch, and updates |

Local profiles can be edited in the built-in editor. The file is checked before it is saved. Ports, recovery, and edge cases are in the [guide](docs/GUIDE.md).

## Comparison

On the same subscription, Clash Lite 0.2.0 used about **94%** less tray memory than FlClash and **92%** less than Clash Verge. The table is a 16 Dec 2026 Windows 11 loopback run of version 0.2.0.

| Client | Window open | Tray | Median single-stream loopback throughput |
| --- | ---: | ---: | ---: |
| **Clash Lite 0.2.0** | **73.05 MiB** | **23.78 MiB** | **103.44 MiB/s** |
| FlClash 0.9.6 | 397.68 MiB | 395.28 MiB | 90.10 MiB/s |
| Clash Verge 2.6.0 | 309.76 MiB | 295.09 MiB | 63.83 MiB/s |

<details>
<summary>How this was measured</summary>

Windows 11 x64, Core Ultra X7 358H, 32 GB RAM.

- [Memory](docs/benchmarks/2026-12-16/) is the mean private working set of each full process tree before later tuning. All three clients used the same real subscription. Verge lightweight mode was off.
- The [loopback retest](docs/benchmarks/2026-12-16/retest/) used `MATCH,DIRECT` and no TUN. Lite ran with HighQoS. The other two ran their bundled cores alone, on the default Windows scheduler.
- A separate idle run on a synthetic profile, with no system-proxy takeover, dropped the tuned process tree from 51.04 MiB with the window open to 6.14 MiB after it closed. That load is different and is not part of the percentages above.

</details>

## Build from source

Install Rust (version pinned in [rust-toolchain.toml](rust-toolchain.toml)), Python 3.9+, and the [platform dependencies](docs/GUIDE.md#构建与启动). On macOS and Linux, use `python3` instead of `python`.

```sh
cargo dev
python scripts/package.py
cargo test --locked
```

`cargo dev` watches the tree. Panel-only edits usually reopen the window and leave the tray and core running. Backend edits restart the dev instance and stop the dev core. Dev data is kept apart from a normal install. The ZIP is written under `target/`. Formatting, tests, and Clippy before a pull request are in [Contributing](CONTRIBUTING.md).

## QQ Group

<p align="center">Scan the QR code in QQ or search for group <strong>1138123994</strong> to join the Clash Lite community.</p>
<p align="center">
  <a href="docs/qq-group.jpg"><img src="docs/qq-group.jpg" width="280" alt="QR code for the Clash Lite QQ group"></a>
</p>

## License

Original code is released under the [PolyForm Noncommercial License 1.0.0](LICENSE). Personal use, study, modification, and pull requests are fine. Do not use the original Clash Lite code commercially without a separate grant. That includes selling the client, paid redistribution, or shipping it as part of a paid proxy service.

Concord is a separate program shipped alongside the app under GPL-3.0-or-later. The noncommercial terms do not apply to it. Redistribution must keep [NOTICE](NOTICE) and the third-party notices in the package.

## Star History

<a href="https://www.star-history.com/#ershisiqiaomingyue/Clash-Lite&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=ershisiqiaomingyue/Clash-Lite&type=Date&theme=dark">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=ershisiqiaomingyue/Clash-Lite&type=Date">
    <img alt="Clash Lite star history" src="https://api.star-history.com/chart?repos=ershisiqiaomingyue/Clash-Lite&type=Date">
  </picture>
</a>
