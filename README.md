<p align="center"><img src="icons/icon.png" width="84" height="84" alt=""></p>

<h1 align="center">Clash Lite</h1>

<p align="center">轻量代理客户端，支持 Windows、macOS、Linux 和 Android</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest"><img src="https://img.shields.io/github/v/release/ClashLite/Clash-Lite?logo=github&amp;color=0969da" alt="最新稳定版"></a>
  <a href="https://github.com/ClashLite/Clash-Lite/releases"><img src="https://img.shields.io/github/downloads/ClashLite/Clash-Lite/total?color=16875d" alt="总下载量"></a>
  <a href="https://t.me/+aDylVteIMMJhZGU1"><img src="https://img.shields.io/badge/Telegram-Join-26A5E4?logo=telegram&amp;logoColor=white" alt="Telegram"></a>
</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest">稳定版</a> ·
  <a href="https://github.com/ClashLite/Clash-Lite/releases">预览版</a> ·
  <a href="https://clashlite.github.io/ClashLite-web/download.html#android">Android</a> ·
  <a href="docs/GUIDE.md">手册</a> ·
  <a href="https://clashlite.github.io/ClashLite-web/">官网</a> ·
  <a href="README.en.md">English</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/preview/home-zh-dark.webp">
    <img src="docs/preview/home-zh-light.webp" width="70.5%" alt="macOS 首页，节点、IP 和流量均为演示数据"></picture>&nbsp;<picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/preview/android-zh-dark.webp">
    <img src="docs/preview/android-zh-light.webp" width="25.91%" alt="安卓版首页，显示实时网速、连接状态和代理出口选择器"></picture>
</p>

## 桌面端内存占用

<p>
  <a href="docs/benchmarks/2026-12-23/README.md"><picture>
    <source media="(max-width: 600px)" srcset="docs/readme/macos-zh-mobile.svg">
    <img src="docs/readme/macos-zh.svg" width="100%" alt="macOS 物理内存占用（含内核），打开界面 55.2 MiB，仅菜单栏 20.2 MiB">
  </picture></a>
</p>
<p>
  <a href="docs/benchmarks/2026-12-26/README.md"><picture>
    <source media="(max-width: 600px)" srcset="docs/readme/windows-zh-mobile.svg">
    <img src="docs/readme/windows-zh.svg" width="100%" alt="Windows 专用工作集（含内核与 Geo 规则），Clash Lite（2026-12-26 Win11 ARM64 虚拟机 Argus 实测）开窗 40.0 MiB、隐藏托盘 18.6 MiB；Clash Verge 317.1 MB、FlClash 465.5 MB（2026-12-22 官网历史数据）">
  </picture></a>
</p>

## 快速上手

**Android**　[下载 ARM64 安装包](https://clashlite.github.io/ClashLite-web/download.html#android)，在「订阅」导入配置，回到首页点击电源按钮。

**桌面端**

1. **安装客户端**　从[稳定版发布页](https://github.com/ClashLite/Clash-Lite/releases/latest)选择适合系统和芯片的安装包。便携版请完整解压后运行。
2. **导入订阅**　在「订阅」粘贴订阅地址或节点分享链接，也可以导入本地 Clash YAML 文件。文件需使用 UTF-8 编码，最大 8 MiB。
3. **选择节点**　导入有效配置后，服务会自动启动。在「节点」选择线路，回到「首页」开启系统代理或 TUN。

关掉窗口后，代理继续运行。右键托盘图标可切换订阅和出站模式，选择「退出」才会停止服务。

<details>
<summary><strong>通过 Scoop 或 Homebrew 安装稳定版</strong></summary>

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
<summary><strong>安装包与系统要求</strong></summary>
<br>

<p>
  <picture>
    <source media="(max-width: 600px)" srcset="docs/readme/packages-zh-mobile.svg">
    <img src="docs/readme/packages-zh.svg" width="100%" alt="Windows 提供 EXE 和 ZIP，macOS 仅提供 DMG，Linux 提供 DEB、RPM、AppImage、TAR.GZ 和 ZIP，Android 9 及以上提供 ARM64 APK">
  </picture>
</p>

- **Windows**　安装包未签名，首次运行可能出现 SmartScreen 提示。
- **macOS**　应用采用临时签名，未经 Apple 公证。首次打开可能需要在「系统设置 → 隐私与安全性」中允许。
- **Linux**　需要 GTK 4.14+ 和 glibc 2.38+。
- **Android**　首次连接时，请在系统弹窗中允许建立 VPN。

安装包内置 Concord 和地理规则数据。桌面版校验值见 <code>SHA256SUMS.txt</code>，APK 的 SHA‑256 见[下载页](https://clashlite.github.io/ClashLite-web/download.html#android)。

</details>

<details open>
<summary><strong>各平台功能支持</strong></summary>
<br>

<p>
  <picture>
    <source media="(max-width: 600px)" srcset="docs/readme/support-zh-mobile.svg">
    <img src="docs/readme/support-zh.svg" width="100%" alt="Windows、macOS、Linux 和 Android 的系统代理、TUN、局域网共享、快捷键、开机自启和后台控制支持情况">
  </picture>
</p>

Android 9 起可选择让哪些应用使用或绕过 VPN。为单个应用指定节点需要 Android 10 及以上。

</details>

<details>
<summary><strong>升级与预览版</strong></summary>

**Android**　旧版 0.1.x 通过原更新通道升级到 0.6.2，之后从主仓库检查更新。请直接覆盖安装，保留原有数据。Android 8 请保留旧版。

**桌面端**　升级前先从托盘退出旧版。订阅、规则和设置保存在独立的数据目录中，升级后会保留。

[预览版](https://github.com/ClashLite/Clash-Lite/releases)带有 `-alpha`、`-beta` 或 `-rc` 标记，可能不稳定。要在应用内接收预览版，请将更新通道切换为「预览版」。

</details>

## 节点与分流

展开代理组，按地区筛选节点，测速后按延迟排序或隐藏超时节点。用「自定义分组」整理常用线路，原订阅保持不变。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/preview/nodes-zh-dark.webp">
    <img src="docs/preview/nodes-zh-light.webp" width="100%" alt="展开的代理组，按地区筛选节点并比较延迟">
  </picture>
</p>

- **按应用和网站分流**　在「规则」里指定直连、节点或代理组。自定义规则和远程规则集会在应用前交给内核校验。
- **自动更新订阅**　每份订阅可单独设置更新周期。新配置通过校验后才会替换旧配置。
- **查看流量和出口**　切换 1 分钟或 5 分钟流量曲线，查看今日和本月用量。IP 信息卡通过 IPQuery 查询出口，可在「编辑卡片」中隐藏。
- **排查连接问题**　测试网站连通性、流媒体和 WebRTC，或复制脱敏诊断报告。

## 开发与贡献

[架构说明](docs/ARCHITECTURE.md) · [贡献指南](CONTRIBUTING.md) · [路线图](docs/ROADMAP.md) · [界面设计](design.md) · [安全漏洞报告](SECURITY.md)

<details>
<summary>从源码运行</summary>

需要 Rust（版本见 [rust-toolchain.toml](rust-toolchain.toml)）、Python 3.9+ 和[平台依赖](docs/GUIDE.md#构建与启动)。Linux 把 `python` 换成 `python3`。

```sh
cargo dev                    # 开发实例，保存源码后自动重启
cargo test --locked          # 单元测试
python scripts/package.py    # 打包便携 ZIP 到 target/
```

开发数据目录与日常安装分开，但重启开发实例时代理连接会短暂中断。

</details>

## 许可

原创代码以 [PolyForm Noncommercial 1.0.0](LICENSE) 发布。个人使用、学习、修改和提交 PR 都可以。未经另行授权，不要把 Clash Lite 原创代码用于盈利，例如售卖客户端、付费分发，或作为收费代理服务的一部分提供。

Concord 是随包分发的独立程序，许可为 GPL-3.0-or-later，不受上述非商业条款约束。国旗图标来自 [Twemoji](https://github.com/twitter/twemoji)（CC-BY 4.0）。再分发请保留 [NOTICE](NOTICE) 及包内的第三方声明。

## 星标历史

<a href="https://www.star-history.com/#ClashLite/Clash-Lite&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date&theme=dark">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date">
    <img alt="Clash Lite 星标历史" src="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date">
  </picture>
</a>
