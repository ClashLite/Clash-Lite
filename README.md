<h1 align="center">
  <img src="icons/icon.png" width="48" align="middle" alt="">
  Clash Lite
</h1>

<p align="center">适用于 Windows、macOS 和 Linux 的轻量桌面代理客户端</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest"><strong>下载稳定版</strong></a>
  &nbsp; · &nbsp;
  <a href="https://github.com/ClashLite/Clash-Lite/releases">预览版</a>
  &nbsp; · &nbsp;
  <a href="docs/GUIDE.md">使用手册</a>
  &nbsp; · &nbsp;
  <a href="https://t.me/+aDylVteIMMJhZGU1">Telegram</a>
  &nbsp; · &nbsp;
  <a href="README.en.md">English</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/preview/home-zh-dark.webp">
    <img src="docs/preview/home-zh-light.webp" width="100%" alt="首页显示当前节点、地区地图、实时流量、出口 IP 和代理组">
  </picture>
</p>

<p align="center"><sub>macOS 开发版截图 · 节点、IP 和流量均为演示数据</sub></p>

## 快速上手

1. **安装客户端**　从[稳定版发布页](https://github.com/ClashLite/Clash-Lite/releases/latest)选择适合系统和芯片的安装包。便携版请完整解压后运行。
2. **导入订阅**　在「订阅」粘贴订阅地址或节点分享链接，也可以导入本地 Clash YAML 文件。文件需使用 UTF-8 编码，最大 8 MiB。
3. **选择节点**　导入有效配置后，服务会自动启动。在「节点」选择线路，回到「首页」开启系统代理或 TUN。

关掉窗口后，代理继续运行。右键托盘图标可切换订阅和出站模式，选择「退出」才会停止服务。

<details>
<summary>安装包、系统要求与升级说明</summary>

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

[预览版](https://github.com/ClashLite/Clash-Lite/releases)带有 `-alpha` 或 `-beta` 标记，可能不稳定。要在应用内接收预览版，请将更新通道切换为「预览版」。

</details>

<details>
<summary>各平台功能支持情况</summary>

| 功能 | Windows | macOS | Linux |
| --- | --- | --- | --- |
| 系统代理 | 支持 | 支持，首次需授权 | GNOME、KDE 支持；其他桌面通过 GNOME 代理设置接管（实验性） |
| TUN | 支持，需管理员身份 | 支持，首次需授权 | 实验性，首次通过 pkexec 授权 |
| 局域网连接 | 支持 | 不支持 | 支持 |
| 全局快捷键 | 支持（实验性） | 支持（实验性） | 依赖桌面的全局快捷键门户（实验性） |
| 开机自启、托盘 | 支持 | 支持（菜单栏） | 支持 |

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

<details>
<summary>星标历史</summary>

<a href="https://www.star-history.com/#ClashLite/Clash-Lite&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date&theme=dark">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date">
    <img alt="Clash Lite 星标历史" src="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date">
  </picture>
</a>

</details>
