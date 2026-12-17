<p align="center"><strong>简体中文</strong> · <a href="README.en.md">English</a></p>

<h1 align="center"><img src="assets/icon.png" width="36" alt=""> Clash Lite</h1>

<p align="center">轻量桌面代理客户端。关窗释放界面内存，托盘继续转发。</p>

## 预览

![Clash Lite 深色首页，使用示例订阅和模拟流量](docs/preview.jpg)

## 下载

从 **[GitHub Releases](https://github.com/ershisiqiaomingyue/Clash-Lite/releases)** 下载对应的 ZIP，完整解压后运行。已包含 Concord 内核和地理规则数据。

| 系统 | 下载 v0.2.1 | 启动 |
| --- | --- | --- |
| Windows x64 | [windows-x64.zip](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.1/ClashLite-0.2.1-windows-x64.zip) | `clashlite.exe` |
| macOS Apple Silicon | [macos-arm64.zip](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.1/ClashLite-0.2.1-macos-arm64.zip) | `Clash Lite.app`（未经 Apple 公证） |
| Linux x64 | [linux-x64.zip](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.1/ClashLite-0.2.1-linux-x64.zip) | `./clashlite`（需 GTK 3 和 AppIndicator） |

首次使用可在「订阅」导入链接或本地配置。Windows 默认尝试开启系统代理，可在设置中关闭。系统代理和 TUN 当前仅支持 Windows。

## 性能对比

同一份订阅下，Clash Lite 的托盘内存比 FlClash 低约 **94%**，比 Clash Verge 低约 **92%**。

| 客户端 | 开窗内存 | 托盘内存 | 本机单流吞吐中位数 |
| --- | ---: | ---: | ---: |
| **Clash Lite 0.2.0** | **73.05 MiB** | **23.78 MiB** | **103.44 MiB/s** |
| FlClash 0.9.6 | 397.68 MiB | 395.28 MiB | 90.10 MiB/s |
| Clash Verge 2.6.0 | 309.76 MiB | 295.09 MiB | 63.83 MiB/s |

2026-12-16，Windows 11 x64，Core Ultra X7 358H，32 GB 内存。[内存测试](docs/benchmarks/2026-12-16/)统计优化前完整进程树的平均私有工作集，Verge 未开轻量模式。[吞吐复测](docs/benchmarks/2026-12-16/retest/)使用本机回环，Lite 启用 HighQoS，另外两款单独运行随包内核。结果不代表公网速度。

## 编译与测试

安装 Rust、Python 3.9+ 和[平台依赖](docs/GUIDE.md#构建与启动)，在仓库根目录运行以下命令。macOS 和 Linux 使用 `python3`。

```sh
python scripts/package.py
cargo test --locked
```

ZIP 输出到 `target/`。开发时运行 `cargo dev`。

[使用手册](docs/GUIDE.md) · [架构与 UI](docs/ARCHITECTURE.md) · [提交 PR](CONTRIBUTING.md) · [非商业许可](LICENSE)
