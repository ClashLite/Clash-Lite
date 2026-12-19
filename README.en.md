<p align="center"><a href="README.md">简体中文</a> · <strong>English</strong></p>

<h1 align="center">
  <img src="icons/icon.png" width="80" alt=""><br>
  Clash Lite
</h1>

<p align="center">
  A lightweight desktop proxy client for Windows, macOS and Linux.<br>
  Closing the window only hides the interface. The proxy keeps running in the tray.
</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest"><strong>Download stable</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/ClashLite/Clash-Lite/releases">Alpha preview</a>
  &nbsp;·&nbsp;
  <a href="docs/GUIDE.md">Guide (Chinese)</a>
  &nbsp;·&nbsp;
  <a href="https://t.me/+aDylVteIMMJhZGU1">Telegram group</a>
</p>

<p align="center">
  <img src="docs/preview-en.jpg" width="840" alt="Dark home page: status, outbound mode and system proxy and TUN switches in one card; live traffic with a 60-second area chart and today and this-month totals">
</p>

## Highlights

| | |
| --- | --- |
| **Close the window, stay online** | The window and tray share one process, and closing the window only frees the interface. The tray and the Concord core keep forwarding. If the core exits unexpectedly, it restarts and restores the system proxy or TUN. |
| **Import almost anything** | Subscription URLs, local Clash YAML, ss / vmess / vless / trojan / hysteria2 / tuic share links and Base64 node lists. A profile is replaced only after it validates, and each subscription can update on its own schedule. |
| **Nodes at a glance** | Region flags read from node names, filters by region, sorting by latency and hiding timed-out nodes, plus one-click latency tests. Create your own proxy groups without editing the subscription. |
| **Routing your way** | Send apps or websites direct, through the proxy or to a group. Custom rules and remote rule sets are checked by the core before they apply. |
| **Every way in** | System proxy, TUN and a kill switch, plus a one-click terminal proxy command on the home page. |
| **Know your traffic** | Live rates and a 60-second chart on the home page, with today and this-month totals. Daily history is kept for 90 days on this device only. |
| **See where you exit** | The home page shows the current exit node and exit IP details (country and region, provider, time zone), with the IP partly hidden by default. It is looked up through the local proxy from ipinfo.io and can be turned off in Edit cards. |
| **Easy troubleshooting** | One-click diagnosis with a redacted report to copy, site connectivity, streaming and WebRTC checks, node download tests and log export. |

<p align="center">
  <img src="docs/preview-proxy-en.jpg" width="840" alt="Proxies page: outbound mode and test settings on top, sort by latency, hide timed out and region filters, node cards with flags, protocol tags and latency">
</p>

## Download

| Release | For | Notes |
| --- | --- | --- |
| [**Stable**](https://github.com/ClashLite/Clash-Lite/releases/latest) | Everyday use | The latest fully verified release |
| [**Alpha preview**](https://github.com/ClashLite/Clash-Lite/releases) | Early adopters willing to report issues | Versions end in `-alpha` and carry the newest features, which may be unstable. In the app, only the Preview update channel offers them |

Each release ships these packages. Pick your system and architecture on the release page:

| Platform | Installer | Portable |
| --- | --- | --- |
| Windows 10 / 11 · x64 | EXE | ZIP |
| Windows 11 · ARM64 | EXE | ZIP |
| macOS 13+ · Apple silicon / Intel (experimental) | DMG · PKG | ZIP |
| Linux · x64 / ARM64 | DEB · RPM | AppImage · TAR.GZ · ZIP |

- Packages include the Concord core and geo rule data. Extract a ZIP completely before running it. Check files against `SHA256SUMS.txt` on the release page.
- Linux needs GTK 4.14+ and glibc 2.38+.
- The Windows installer is unsigned, so SmartScreen may warn on first run.
- macOS builds are experimental and return with the next release after v0.4.2. The app is ad-hoc signed and not notarized by Apple, so allow it under System Settings → Privacy & Security the first time you open it.
- Before upgrading, choose Quit from the tray. Subscriptions, rules and settings live in a separate data directory and carry over.

## Platform support

| Feature | Windows | macOS (experimental) | Linux |
| --- | --- | --- | --- |
| System proxy | Yes | Yes, authorized once | GNOME and KDE; other desktops through the GNOME proxy settings (experimental) |
| TUN | Yes, run as administrator | Experimental, authorized once | Experimental, authorized once through pkexec |
| LAN connections | Yes | No | Yes |
| Global shortcuts | Yes (experimental) | Yes (experimental) | Through the desktop's global shortcuts portal (experimental) |
| Launch at login, tray | Yes | Yes (menu bar) | Yes |

## Getting started

1. Install, or extract a portable package to a new folder and launch it.
2. In Subscriptions, import a URL, a local Clash YAML or share links. Files must be UTF-8 and at most 8 MiB.
3. The core starts once a usable profile exists. Turn on the system proxy or TUN on the home page and pick nodes in Proxies.

Right-click the tray to switch outbound mode, subscription and access method, or to quit. The [guide](docs/GUIDE.md) covers every page and setting.

## Run from source

You need Rust (version in [rust-toolchain.toml](rust-toolchain.toml)), Python 3.9+ and the [platform dependencies](docs/GUIDE.md#构建与启动). On Linux, use `python3` for `python`.

```sh
cargo dev                    # development instance, restarts when sources change
cargo test --locked          # unit tests
python scripts/package.py    # portable ZIP in target/
```

Development data is kept apart from your everyday install, but restarting the development instance briefly interrupts proxied connections. See the [architecture notes](docs/ARCHITECTURE.md) for how modules fit together and the [contributing guide](CONTRIBUTING.md) for formatting, tests and Clippy before you commit.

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
