<p align="center"><strong>简体中文</strong> · <a href="README.en.md">English</a></p>

<h1 align="center">
  <img src="assets/icon.png" width="80" alt=""><br>
  Clash Lite
</h1>

<p align="center">
  轻量桌面代理客户端。<br>
  关掉窗口，界面退出并释放内存；托盘里的转发继续工作。
</p>

<p align="center">
  <a href="https://github.com/ershisiqiaomingyue/Clash-Lite/releases/tag/v0.2.6"><strong>下载 v0.2.6</strong></a>
  &nbsp;·&nbsp;
  <a href="docs/GUIDE.md">使用手册</a>
  &nbsp;·&nbsp;
  <a href="docs/ARCHITECTURE.md">架构</a>
  &nbsp;·&nbsp;
  <a href="#qq-交流群">QQ 交流群</a>
  &nbsp;·&nbsp;
  <a href="LICENSE">非商业许可</a>
</p>

<p align="center">
  <img src="docs/preview.jpg" width="840" alt="深色首页：规则模式运行中，系统代理已开启，示例订阅 Daily.yaml 与模拟流量">
</p>

## 它如何保持轻

面板、托盘和内核是分开的。你看界面时才启动 [GPUI](https://gpui.rs/) 窗口；关掉窗口后，这块渲染进程退出。Rust 托盘宿主继续管理订阅、恢复和 [Concord](https://github.com/concord-net/concord) 子进程，应用流量由 Concord 直接转发。

| 关窗之后 | 再次打开 | 配置放在哪 |
| --- | --- | --- |
| 托盘和 Concord 保持运行，已建立的连接继续转发 | 左键托盘或再次启动，宿主把当前状态交给新面板 | 订阅、偏好和快照在本机数据目录，明文保存。不要分享该目录 |

系统代理和 TUN 目前只在 Windows 上提供。macOS 与 Linux 提供托盘和面板安装包，桌面交互尚未完成实测。

## 下载

**[v0.2.6 · 更新说明](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/tag/v0.2.6)** · [SHA-256](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/SHA256SUMS.txt)

| 平台 | 安装包 | 便携版 |
| --- | --- | --- |
| Windows 10 / 11 x64 | [EXE](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-windows-x64-setup.exe) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-windows-x64.zip) |
| macOS Apple Silicon | [DMG](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.dmg) · [PKG](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.pkg) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.zip) |
| Linux x64 | [DEB](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.deb) · [RPM](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.rpm) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.zip) · [TAR.GZ](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.tar.gz) |

安装包内含 Concord 和地理规则数据。ZIP 请完整解压后再运行。Windows 安装包未签名，macOS 应用未经 Apple 公证。GitHub 自动附带的 Source code 资产是源码包。

升级前先从托盘「退出」结束旧版。关闭窗口只释放界面。

## 开始使用

1. 安装，或把便携包解压到新目录后启动。
2. 在「订阅」导入链接或本地 Clash YAML。文件须为 UTF-8，最大 8 MiB。
3. 有可用订阅后内核会启动。Windows 默认尝试开启系统代理，可在「设置 → 本地代理」关闭。TUN 需手动开启，并以管理员身份运行。

右键托盘可以切换出站模式、订阅和接入方式，或退出程序。设置里可检查更新；下载在面板关闭后仍会继续。

侧栏页面：

| 页面 | 做什么 |
| --- | --- |
| 首页 | 内核状态、监听地址、接入开关，以及最近 60 次流量采样 |
| 代理 | 规则、全局或直连；展开分组、搜索、测速并切换节点 |
| 订阅 | 本地文件或 HTTP(S) 链接。校验通过后才替换。可按订阅单独定时更新 |
| 连接 | 当前活动连接的进程、目标、命中规则和速率。只在这个页面可见时拉取 |
| 规则 | 按进程名指定直连或代理组。规则跟订阅走，更新订阅时保留 |
| 日志 / 测试 | 本次面板会话的应用日志；对若干站点做连通检查 |
| 设置 | 主题、默认页、混合端口、启动时系统代理，以及版本更新 |

本地订阅可以用内置编辑器修改，保存前会先校验。更细的行为、端口和恢复说明见[使用手册](docs/GUIDE.md)。

## 对照

同一份订阅下，Clash Lite 0.2.0 的托盘内存比 FlClash 低约 **94%**，比 Clash Verge 低约 **92%**。表中是 2026-12-16 的 Windows 11 本机结果，吞吐测的是回环，对应的是 0.2.0。

| 客户端 | 开窗内存 | 托盘内存 | 本机单流吞吐中位数 |
| --- | ---: | ---: | ---: |
| **Clash Lite 0.2.0** | **73.05 MiB** | **23.78 MiB** | **103.44 MiB/s** |
| FlClash 0.9.6 | 397.68 MiB | 395.28 MiB | 90.10 MiB/s |
| Clash Verge 2.6.0 | 309.76 MiB | 295.09 MiB | 63.83 MiB/s |

<details>
<summary>测量条件</summary>

Windows 11 x64，Core Ultra X7 358H，32 GB 内存。

- [内存](docs/benchmarks/2026-12-16/)统计优化前完整进程树的平均私有工作集。三款使用同一份真实订阅。Verge 未开轻量模式。
- [吞吐复测](docs/benchmarks/2026-12-16/retest/)走本机回环，规则为 `MATCH,DIRECT`，未开 TUN。Lite 启用 HighQoS；另外两款单独运行随包内核，使用 Windows 默认调度。
- 另一次合成配置、未接管系统代理的空闲测试里，优化后的完整进程树从开窗 51.04 MiB 降到关窗 6.14 MiB。负载与上表不同，不参与降幅计算。

</details>

## 从源码运行

需要 Rust（版本写在 [rust-toolchain.toml](rust-toolchain.toml)）、Python 3.9+ 和[平台依赖](docs/GUIDE.md#构建与启动)。macOS 和 Linux 把 `python` 换成 `python3`。

```sh
cargo dev
python scripts/package.py
cargo test --locked
```

`cargo dev` 监听源码。只改面板时通常重开窗口，托盘和内核保留；改后台会重启开发实例并停掉开发内核。开发数据目录与日常安装分开。ZIP 写到 `target/`。提交前的格式、测试和 Clippy 见[贡献指南](CONTRIBUTING.md)。

## QQ 交流群

<p align="center">用 QQ 扫描下方二维码，或搜索群号 <strong>1138123994</strong> 加入 Clash Lite 交流群。</p>
<p align="center">
  <a href="docs/qq-group.jpg"><img src="docs/qq-group.jpg" width="280" alt="Clash Lite QQ 交流群二维码"></a>
</p>

## 许可

原创代码以 [PolyForm Noncommercial 1.0.0](LICENSE) 发布。个人使用、学习、修改和提交 PR 都可以。未经另行授权，不要把 Clash Lite 原创代码用于盈利，例如售卖客户端、付费分发，或作为收费代理服务的一部分提供。

Concord 是随包分发的独立程序，许可为 GPL-3.0-or-later，不受上述非商业条款约束。再分发请保留 [NOTICE](NOTICE) 及包内的第三方声明。

## 星标历史

<a href="https://www.star-history.com/#ershisiqiaomingyue/Clash-Lite&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=ershisiqiaomingyue/Clash-Lite&type=Date&theme=dark">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=ershisiqiaomingyue/Clash-Lite&type=Date">
    <img alt="Clash Lite 星标历史" src="https://api.star-history.com/chart?repos=ershisiqiaomingyue/Clash-Lite&type=Date">
  </picture>
</a>
