<p align="center"><strong>简体中文</strong> · <a href="README.en.md">English</a></p>

<h1 align="center">
  <img src="icons/icon.png" width="80" alt=""><br>
  Clash Lite
</h1>

<p align="center">
  轻量的桌面代理客户端，Windows、macOS 和 Linux 可用。<br>
  关掉窗口只收起界面，托盘里的代理继续工作。
</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest"><strong>下载稳定版</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/ClashLite/Clash-Lite/releases">预览版</a>
  &nbsp;·&nbsp;
  <a href="docs/GUIDE.md">使用手册</a>
  &nbsp;·&nbsp;
  <a href="https://t.me/+aDylVteIMMJhZGU1">Telegram 交流群</a>
</p>

<p align="center">
  <img src="docs/preview.jpg" width="840" alt="深色首页：运行状态、出站模式和系统代理、TUN 开关集中在状态卡，实时流量显示 60 秒面积图和今日、本月用量">
</p>

## 亮点

| 功能 | 说明 |
| --- | --- |
| **关窗不断网** | 窗口和托盘共用一个进程，关掉窗口只释放界面。托盘和 Concord 内核继续转发，内核意外退出会自动重启并恢复系统代理或 TUN。 |
| **导入什么都行** | 订阅链接、本地 Clash YAML、ss / vmess / vless / trojan / hysteria2 / tuic 分享链接和 Base64 节点列表。校验通过才替换，可按订阅定时更新。 |
| **节点一眼看清** | 按节点名识别地区并显示国旗，可按地区筛选、按延迟排序、隐藏超时节点，一键测速；可新建自己的代理分组，不改订阅文件。 |
| **分流按你来** | 按程序或网站指定直连、代理或分组；支持自定义规则和远程规则集，保存前由内核校验。 |
| **接管方式齐全** | 系统代理、TUN、断网保护；可设置不走代理的地址，关闭 IPv6 或静默启动到托盘。 |
| **流量心里有数** | 首页实时速度与 60 秒曲线，今日、本月用量；按天保存 90 天历史，只存在本机。 |
| **出口一目了然** | 首页通过 IPQuery 查询本机直连或代理出口的公网 IP，显示所在地、网络类型和可用的风险评分。可在「编辑卡片」中隐藏。 |
| **出问题好排查** | 一键诊断并复制脱敏报告，网站连通性、流媒体和 WebRTC 检测，节点下载测速，日志可导出。 |

<p align="center">
  <img src="docs/preview-proxy.jpg" width="840" alt="深色代理组页面，展示示例节点、地区筛选和延迟色条">
</p>

## 下载

| 版本 | 适合谁 | 说明 |
| --- | --- | --- |
| [**稳定版**](https://github.com/ClashLite/Clash-Lite/releases/latest) | 日常使用 | 经过完整验证的最新正式版 |
| [**预览版**](https://github.com/ClashLite/Clash-Lite/releases) | 想抢先体验、愿意反馈问题 | 版本号带 `-alpha` 或 `-beta`，包含最新功能，可能不稳定；应用内只推送给更新通道选了「预览版」的用户 |

每个版本都提供以下安装包，在发布页按系统和架构选择：

| 平台 | 安装包 | 便携版 |
| --- | --- | --- |
| Windows 10 / 11 · x64 | EXE | ZIP |
| Windows 11 · ARM64 | EXE | ZIP |
| macOS 13+ · Apple 芯片 / Intel | DMG · PKG | ZIP |
| Linux · x64 / ARM64 | DEB · RPM | AppImage · TAR.GZ · ZIP |

- 安装包内含 Concord 内核和地理规则数据，ZIP 请完整解压后运行。可用发布页的 `SHA256SUMS.txt` 校验文件。
- Linux 需要 GTK 4.14+ 和 glibc 2.38+。
- Windows 安装包未签名，首次运行可能出现 SmartScreen 提示。
- macOS 版应用为临时签名，未经 Apple 公证，首次打开需在「系统设置 → 隐私与安全性」中允许。
- 升级前先从托盘「退出」旧版。订阅、规则和设置保存在独立的数据目录，升级后继续使用。

## 系统支持

| 功能 | Windows | macOS | Linux |
| --- | --- | --- | --- |
| 系统代理 | 支持 | 支持，首次需授权 | GNOME、KDE 支持；其他桌面通过 GNOME 代理设置接管（实验性） |
| TUN | 支持，需管理员身份 | 支持，首次需授权 | 实验性，首次通过 pkexec 授权 |
| 局域网连接 | 支持 | 不支持 | 支持 |
| 全局快捷键 | 支持（实验性） | 支持（实验性） | 依赖桌面的全局快捷键门户（实验性） |
| 开机自启、托盘 | 支持 | 支持（菜单栏） | 支持 |

## 开始使用

1. 安装，或把便携包解压到新目录后启动。
2. 在「订阅」导入链接、本地 Clash YAML 或分享链接。文件须为 UTF-8，最大 8 MiB。
3. 有可用订阅后内核自动启动。到首页打开系统代理或 TUN，在「代理」选择节点。

右键托盘可以切换出站模式、订阅和接入方式，或退出程序。各页面和设置的详细说明见[使用手册](docs/GUIDE.md)。

## 从源码运行

需要 Rust（版本见 [rust-toolchain.toml](rust-toolchain.toml)）、Python 3.9+ 和[平台依赖](docs/GUIDE.md#构建与启动)。Linux 把 `python` 换成 `python3`。

```sh
cargo dev                    # 开发实例，保存源码后自动重启
cargo test --locked          # 单元测试
python scripts/package.py    # 打包便携 ZIP 到 target/
```

开发数据目录与日常安装分开，但重启开发实例时代理连接会短暂中断。模块分工见[架构说明](docs/ARCHITECTURE.md)，提交前的格式、测试和 Clippy 要求见[贡献指南](CONTRIBUTING.md)。

[路线图](docs/ROADMAP.md) · [界面设计指南](design.md) · [安全漏洞报告](SECURITY.md)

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
