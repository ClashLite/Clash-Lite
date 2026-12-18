<p align="center"><strong>简体中文</strong> · <a href="README.en.md">English</a></p>

<h1 align="center">
  <img src="icons/icon.png" width="80" alt=""><br>
  Clash Lite
</h1>

<p align="center">
  轻量桌面代理客户端。<br>
  关掉窗口，界面藏起；托盘里的转发继续工作。
</p>

<p align="center">
  <a href="https://github.com/ClashLite/Clash-Lite/releases/latest"><strong>下载</strong></a>
  &nbsp;·&nbsp;
  <a href="docs/GUIDE.md">使用手册</a>
  &nbsp;·&nbsp;
  <a href="docs/ARCHITECTURE.md">架构</a>
  &nbsp;·&nbsp;
  <a href="https://t.me/+aDylVteIMMJhZGU1">Telegram 交流群</a>
  &nbsp;·&nbsp;
  <a href="LICENSE">非商业许可</a>
</p>

<p align="center">
  <img src="docs/preview.jpg" width="840" alt="深色首页：规则模式运行中，系统代理已开启，示例订阅 Daily.yaml 与模拟流量"><br>
  <sub>旧版界面示例，当前 NSH 版可自定义首页卡片。</sub>
</p>

## 它如何保持轻

窗口和托盘共用一个进程，Concord 独立运行。界面用 [NSH](https://nsh.dev/) 绘制。关掉窗口只藏起界面，托盘里的转发继续工作。Rust 服务管理订阅、恢复和 [Concord](https://github.com/concord-net/concord) 子进程，应用流量由 Concord 直接转发。只有托盘里的「退出」会停掉内核。

| 关窗之后 | 再次打开 | 配置放在哪 |
| --- | --- | --- |
| 托盘和 Concord 保持运行，已建立的连接继续转发 | 通过托盘或再次启动应用返回窗口 | Windows 用 DPAPI 保护保存的远程订阅链接。配置快照仍可能包含明文凭据，请勿分享数据目录 |

Windows、macOS 和 Linux（GNOME、KDE）支持系统代理。macOS 首次开启时可能要求授权，停止或退出时自动恢复。Windows 支持 TUN，macOS 和 Linux 提供实验性 TUN，首次授权后可直接切换并记住开关状态。

## 下载

**[v0.3.4 · 更新说明](https://github.com/ClashLite/Clash-Lite/releases/tag/v0.3.4)** · [SHA-256](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/SHA256SUMS.txt)

| 平台 | 安装包 | 便携版 |
| --- | --- | --- |
| Windows 10 / 11 x64 | [EXE](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-windows-x64-setup.exe) | [ZIP](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-windows-x64.zip) |
| Windows 11 ARM64 | 下一版起提供 EXE | 下一版起提供 ZIP |
| macOS 13+ Apple Silicon | [DMG](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-macos-arm64.dmg) · [PKG](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-macos-arm64.pkg) | [ZIP](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-macos-arm64.zip) |
| macOS 13+ Intel | 下一版起提供 DMG 和 PKG | 下一版起提供 ZIP |
| Linux x64 · GTK ≥ 4.14 · glibc ≥ 2.38 | [DEB](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-linux-x64.deb) · [RPM](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-linux-x64.rpm) | [ZIP](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-linux-x64.zip) · [TAR.GZ](https://github.com/ClashLite/Clash-Lite/releases/download/v0.3.4/ClashLite-0.3.4-linux-x64.tar.gz) · 下一版起提供 AppImage |
| Linux ARM64 · GTK ≥ 4.14 · glibc ≥ 2.38 | 下一版起提供 DEB 和 RPM | 下一版起提供 AppImage、ZIP 和 TAR.GZ |

安装包内含 Concord 和地理规则数据。ZIP 请完整解压后再运行。Windows 安装包未签名，macOS 应用未经 Apple 公证。GitHub 自动附带的 Source code 资产是源码包。

升级前先从托盘「退出」结束旧版。关闭窗口只释放界面。Windows 安装向导会在确认安装后自动卸载旧版，再安装新版。订阅、分流规则和偏好设置保存在独立的数据目录中，升级后继续使用。

## 开始使用

1. 安装，或把便携包解压到新目录后启动。
2. 在「订阅」导入链接或本地 Clash YAML。文件须为 UTF-8，最大 8 MiB。
3. 有可用订阅后内核会启动。Windows 默认尝试开启系统代理，可在「设置 → 系统设置」关闭。TUN 需手动开启。Windows 需以管理员身份运行，macOS 和 Linux 首次按提示授权（Linux 使用 pkexec），之后恢复上次的开关状态。

右键托盘可以切换出站模式、订阅和接入方式，或退出程序。设置里可检查更新；下载在面板关闭后仍会继续。

侧栏页面：

| 页面 | 做什么 |
| --- | --- |
| 首页 | 内核状态、监听地址、接入开关，以及最近约一分钟的流量曲线 |
| 代理 | 规则、全局或直连；展开分组、搜索、测速并切换节点 |
| 订阅 | 本地文件或 HTTP(S) 链接。校验通过后才替换。可按订阅单独定时更新 |
| 连接 | 当前活动连接的进程、目标、命中规则和速率。只在这个页面可见时拉取 |
| 规则 | 按进程名或网站域名指定直连或代理组。规则跟订阅走，更新订阅时保留 |
| 日志 / 测试 | 应用与内核日志、网站连通性、流媒体和 WebRTC 检测、节点下载测速 |
| 设置 | 主题、语言、默认页、混合端口、开机自启、断网保护、DNS、订阅链接保护，以及版本更新 |

本地订阅可以用内置编辑器修改，保存前会先校验。更细的行为、端口和恢复说明见[使用手册](docs/GUIDE.md)。

## 对照

以下为旧版 GPUI 测试数据，NSH 版尚未复测。

同一份订阅下，Clash Lite 0.2.0 的托盘内存比 FlClash 低约 **94%**，比 Clash Verge 低约 **92%**。表中是 2026-12-16 的 Windows 11 本机结果，吞吐测的是回环，对应的是 0.2.0。

| 客户端 | 开窗内存 | 托盘内存 | 本机单流吞吐中位数 |
| --- | ---: | ---: | ---: |
| **Clash Lite 0.2.0** | **73.05 MiB** | **23.78 MiB** | **103.44 MiB/s** |
| FlClash 0.9.6 | 397.68 MiB | 395.28 MiB | 90.10 MiB/s |
| Clash Verge 2.6.0 | 309.76 MiB | 295.09 MiB | 63.83 MiB/s |

<details>
<summary>测量条件</summary>

Windows 11 x64，Core Ultra X7 358H，32 GB 内存。

- [内存](archive/benchmarks/2026-12-16/)统计优化前完整进程树的平均私有工作集。三款使用同一份真实订阅。Verge 未开轻量模式。
- [吞吐复测](archive/benchmarks/2026-12-16/retest/)走本机回环，规则为 `MATCH,DIRECT`，未开 TUN。Lite 启用 HighQoS；另外两款单独运行随包内核，使用 Windows 默认调度。
- 另一次合成配置、未接管系统代理的空闲测试里，优化后的完整进程树从开窗 51.04 MiB 降到关窗 6.14 MiB。负载与上表不同，不参与降幅计算。

</details>

## 从源码运行

需要 Rust（版本写在 [rust-toolchain.toml](rust-toolchain.toml)）、Python 3.9+ 和[平台依赖](docs/GUIDE.md#构建与启动)。macOS 和 Linux 把 `python` 换成 `python3`。

```sh
cargo dev
python scripts/package.py
cargo test --locked
```

`cargo dev` 监听源码。保存改动会重新编译并重启开发实例，代理连接可能短暂中断。开发数据目录与日常安装分开。ZIP 写到 `target/`。提交前的格式、测试和 Clippy 见[贡献指南](CONTRIBUTING.md)。

## 社区交流

[加入 Clash Lite Telegram 交流群](https://t.me/+aDylVteIMMJhZGU1)

## 许可

原创代码以 [PolyForm Noncommercial 1.0.0](LICENSE) 发布。个人使用、学习、修改和提交 PR 都可以。未经另行授权，不要把 Clash Lite 原创代码用于盈利，例如售卖客户端、付费分发，或作为收费代理服务的一部分提供。

Concord 是随包分发的独立程序，许可为 GPL-3.0-or-later，不受上述非商业条款约束。再分发请保留 [NOTICE](NOTICE) 及包内的第三方声明。

## 星标历史

<a href="https://www.star-history.com/#ClashLite/Clash-Lite&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date&theme=dark">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date">
    <img alt="Clash Lite 星标历史" src="https://api.star-history.com/chart?repos=ClashLite/Clash-Lite&type=Date">
  </picture>
</a>
