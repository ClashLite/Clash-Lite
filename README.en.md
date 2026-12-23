<p align="center"><img src="icons/icon.png" width="84" height="84" alt=""></p>

<h1 align="center">Clash Lite</h1>

<p align="center">A lightweight desktop proxy client for Windows, macOS and Linux</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest"><img src="https://img.shields.io/github/v/release/ClashLite/Clash-Lite?logo=github&amp;color=0969da" alt="Latest release"></a>
  <a href="https://github.com/ClashLite/Clash-Lite/releases"><img src="https://img.shields.io/github/downloads/ClashLite/Clash-Lite/total?color=16875d" alt="Total downloads"></a>
  <a href="https://t.me/+aDylVteIMMJhZGU1"><img src="https://img.shields.io/badge/Telegram-Join-26A5E4?logo=telegram&amp;logoColor=white" alt="Telegram"></a>
</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest">Download</a> ·
  <a href="https://github.com/ClashLite/Clash-Lite/releases">Previews</a> ·
  <a href="docs/GUIDE.md">Guide</a> ·
  <a href="https://clashlite.github.io/ClashLite-web/">Site</a> ·
  <a href="README.md">中文</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/preview/home-en-dark.webp">
    <img src="docs/preview/home-en-light.webp" width="100%" alt="Home with the selected node, region map, live traffic, exit IP and proxy group">
  </picture>
</p>

<p align="center"><sub>Captured on macOS from a development build with sample nodes, IP and traffic</sub></p>

## Quick start

1. **Install Clash Lite.** Choose your OS and processor on the [stable release page](https://github.com/ClashLite/Clash-Lite/releases/latest). Extract portable packages fully before launching.
2. **Add a profile.** In **Subscriptions**, paste a subscription URL or share link, or import a local Clash YAML file (UTF-8, up to 8 MiB).
3. **Pick a node.** The service starts when a valid profile is available. Choose a node in **Server Nodes**, then turn on System proxy or TUN mode in **Home**.

The proxy keeps running when you close the window. Right-click the tray icon to switch profiles or modes. Choose **Quit** to stop the service.

<details>
<summary>Packages, requirements and upgrades</summary>

<img src="docs/readme/packages-en.svg" width="100%" alt="Windows EXE and ZIP, macOS DMG, PKG and ZIP, Linux DEB, RPM, AppImage, TAR.GZ and ZIP">

- Packages include the Concord core and geo rule data. Extract a ZIP completely before running it. Check files against `SHA256SUMS.txt` on the release page.
- Linux needs GTK 4.14+ and glibc 2.38+.
- The Windows installer is unsigned, so SmartScreen may warn on first run.
- macOS builds are ad-hoc signed and not notarized by Apple, so allow the app under System Settings → Privacy & Security the first time you open it.
- Before upgrading, choose Quit from the tray. Subscriptions, rules and settings live in a separate data directory and carry over.

[Preview builds](https://github.com/ClashLite/Clash-Lite/releases) carry an `-alpha` or `-beta` suffix and may be unstable. Choose the Preview update channel to receive them in the app.

</details>

<details>
<summary>Platform support</summary>

<img src="docs/readme/support-en.svg" width="100%" alt="System proxy, TUN, LAN, shortcuts and tray support by platform">

</details>

## Nodes and routing

Expand a group to filter nodes by region, test latency and hide timeouts. Create custom groups for your favorite routes without editing the original profile.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/preview/nodes-en-dark.webp">
    <img src="docs/preview/nodes-en-light.webp" width="100%" alt="An expanded proxy group with region filters and latency for each node">
  </picture>
</p>

- **Route by app or site.** Send traffic directly, through a specific node or to a proxy group. The core checks custom rules and remote rule sets before applying them.
- **Schedule updates.** Set an interval for each subscription. New profiles replace cached copies only after validation.
- **Monitor traffic.** Switch between 1-minute and 5-minute views and check daily and monthly totals. The IP card uses IPQuery to look up your exit address. You can hide it in Edit cards.
- **Troubleshoot connections.** Check websites, streaming services and WebRTC, or copy a redacted diagnostic report.

## Memory usage

<img src="docs/readme/macos-en.svg" width="100%" alt="Clash Lite physical footprint with the window open and in the menu bar">

Measured on an Apple M4 with 12 synthetic nodes and an idle proxy. Each figure is the median of 12 one-second process totals. [Method and raw samples](docs/benchmarks/2026-12-23/README.md)

<img src="docs/readme/windows-en.svg" width="100%" alt="Historical Windows readings with the window open, Clash Lite 59.9 MB, Clash Verge 317.1 MB and FlClash 465.5 MB">

The [Windows measurements](https://clashlite.github.io/ClashLite-web/#memory) used different workloads and settings across clients. Windows private working set and macOS physical footprint are not directly comparable.

## Development

[Architecture](docs/ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) · [Roadmap](docs/ROADMAP.md) · [UI design](design.md) · [Security](SECURITY.md) (Chinese)

<details>
<summary>Run from source</summary>

You need Rust (version in [rust-toolchain.toml](rust-toolchain.toml)), Python 3.9+ and the [platform dependencies](docs/GUIDE.md#构建与启动). On Linux, use `python3` for `python`.

```sh
cargo dev                    # development instance, restarts when sources change
cargo test --locked          # unit tests
python scripts/package.py    # portable ZIP in target/
```

Development data is kept apart from your everyday install, but restarting the development instance briefly interrupts proxied connections.

</details>

## License

Original code is released under [PolyForm Noncommercial 1.0.0](LICENSE). Personal use, study, modification and pull requests are welcome. Without separate permission, do not use Clash Lite's original code for profit, such as selling the client, paid distribution, or as part of a paid proxy service.

Concord is a separate bundled program licensed GPL-3.0-or-later and is not subject to the noncommercial terms above. Flag icons come from [Twemoji](https://github.com/twitter/twemoji) (CC-BY 4.0). Keep [NOTICE](NOTICE) and the bundled third-party notices when redistributing.

## Star history

<a href="https://www.star-history.com/#ClashLite/Clash-Lite&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date&theme=dark">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date">
    <img alt="Clash Lite star history" src="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date">
  </picture>
</a>
