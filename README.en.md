<p align="center"><img src="icons/icon.png" width="84" height="84" alt=""></p>

<h1 align="center">Clash Lite</h1>

<p align="center">A lightweight proxy client for Windows, macOS, Linux and Android</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest"><img src="https://img.shields.io/github/v/release/ClashLite/Clash-Lite?logo=github&amp;color=0969da" alt="Latest release"></a>
  <a href="https://github.com/ClashLite/Clash-Lite/releases"><img src="https://img.shields.io/github/downloads/ClashLite/Clash-Lite/total?color=16875d" alt="Total downloads"></a>
  <a href="https://t.me/+aDylVteIMMJhZGU1"><img src="https://img.shields.io/badge/Telegram-Join-26A5E4?logo=telegram&amp;logoColor=white" alt="Telegram"></a>
</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest">Stable</a> ·
  <a href="https://github.com/ClashLite/Clash-Lite/releases">Previews</a> ·
  <a href="https://clashlite.github.io/ClashLite-web/download.html#android">Android</a> ·
  <a href="docs/GUIDE.md">Guide</a> ·
  <a href="https://clashlite.github.io/ClashLite-web/">Site</a> ·
  <a href="README.md">中文</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/preview/home-en-dark.webp">
    <img src="docs/preview/home-en-light.webp" width="68.6%" alt="macOS home showing demo nodes, IP and traffic"></picture>&nbsp;<picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/preview/android-en-dark.webp">
    <img src="docs/preview/android-en-light.webp" width="27.84%" alt="Android home showing transfer speeds, connection status and exit selection"></picture>
</p>

## Desktop memory usage

<p>
  <a href="docs/benchmarks/2026-12-23/README.md"><picture>
    <source media="(max-width: 600px)" srcset="docs/readme/macos-en-mobile.svg">
    <img src="docs/readme/macos-en.svg" width="100%" alt="macOS physical footprint (including core), 55.2 MiB open and 20.2 MiB in the menu bar">
  </picture></a>
</p>
<p>
  <a href="docs/benchmarks/2026-12-26/README.md"><picture>
    <source media="(max-width: 600px)" srcset="docs/readme/windows-en-mobile.svg">
    <img src="docs/readme/windows-en.svg" width="100%" alt="Windows private working set (including core and Geo rules): Clash Lite (2026-12-26 Win11 ARM64 VM via Argus) 40.0 MiB open and 18.6 MiB in tray; Clash Verge 317.1 MB and FlClash 465.5 MB (2026-12-22 website records)">
  </picture></a>
</p>

## Quick start

**Android**　[Download the ARM64 APK](https://clashlite.github.io/ClashLite-web/download.html#android), import a profile under **Profiles**, then tap the power button on **Home**.

**Desktop**

1. **Install Clash Lite.** Choose your OS and processor on the [stable release page](https://github.com/ClashLite/Clash-Lite/releases/latest). Extract portable packages fully before launching.
2. **Add a profile.** In **Subscriptions**, paste a subscription URL or share link, or import a local Clash YAML file (UTF-8, up to 8 MiB).
3. **Pick a node.** The service starts when a valid profile is available. Choose a node in **Server Nodes**, then turn on System proxy or TUN mode in **Home**.

The proxy keeps running when you close the window. Right-click the tray icon to switch profiles or modes. Choose **Quit** to stop the service.

<details>
<summary><strong>Install the stable release with Scoop or Homebrew</strong></summary>

**Windows · [Scoop](https://github.com/ClashLite/scoop-bucket)**

```powershell
scoop bucket add clashlite https://github.com/ClashLite/scoop-bucket
scoop install clashlite/clashlite
```

**macOS · [Homebrew](https://github.com/ClashLite/homebrew-tap)**

```sh
brew tap clashlite/tap
brew install --cask clashlite/tap/clashlite
```

</details>

<details open>
<summary><strong>Packages and system requirements</strong></summary>
<br>

<p>
  <picture>
    <source media="(max-width: 600px)" srcset="docs/readme/packages-en-mobile.svg">
    <img src="docs/readme/packages-en.svg" width="100%" alt="Windows EXE and ZIP, macOS DMG only, Linux DEB, RPM, AppImage, TAR.GZ and ZIP, Android 9+ ARM64 APK">
  </picture>
</p>

- **Windows** — The installer is unsigned. SmartScreen may show a warning on first launch.
- **macOS** — The app is ad-hoc signed and not notarized. You may need to allow it in System Settings → Privacy & Security.
- **Linux** — Requires GTK 4.14+ and glibc 2.38+.
- **Android** — Allow the system VPN request when you first connect.

All packages include Concord and geo data. Check desktop packages against <code>SHA256SUMS.txt</code> on the release page. The download page provides a separate SHA-256 checksum for the Android APK.

</details>

<details open>
<summary><strong>Platform support</strong></summary>
<br>

<p>
  <picture>
    <source media="(max-width: 600px)" srcset="docs/readme/support-en-mobile.svg">
    <img src="docs/readme/support-en.svg" width="100%" alt="Windows, macOS, Linux and Android support for system proxy, TUN, LAN sharing, global shortcuts, autostart and background controls">
  </picture>
</p>

On Android 9 and later, you can include or exclude apps from the VPN. Assigning a specific node to an app requires Android 10 or later.

</details>

<details>
<summary><strong>Upgrades and previews</strong></summary>

**Android**　Use the original updater to upgrade from 0.1.x to 0.6.2. Subsequent updates come from the main repository. Install over the existing copy to keep your data. On Android 8, stay on the older version.

**Desktop**　Choose Quit from the tray before upgrading. Profiles, rules and settings are kept in a separate directory and carry over.

[Preview builds](https://github.com/ClashLite/Clash-Lite/releases) carry an `-alpha`, `-beta`, or `-rc` suffix and may be unstable. Choose the Preview update channel to receive them in the app.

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
