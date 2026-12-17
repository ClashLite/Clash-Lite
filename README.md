<p align="center"><strong>简体中文</strong> · <a href="README.en.md">English</a></p>

<h1 align="center"><img src="assets/icon.png" width="36" alt=""> Clash Lite</h1>

<p align="center">轻量桌面代理客户端。关窗释放界面内存，托盘继续转发。</p>

## 预览

![Clash Lite 深色首页，使用示例订阅和模拟流量](docs/preview.jpg)

## 下载

**[v0.2.6 · 更新说明](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/tag/v0.2.6)** · [SHA-256](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/SHA256SUMS.txt)

| 平台 | 安装包 | 便携版 |
| --- | --- | --- |
| Windows 10 / 11 x64 | [EXE](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-windows-x64-setup.exe) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-windows-x64.zip) |
| macOS Apple Silicon | [DMG](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.dmg) · [PKG](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.pkg) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-macos-arm64.zip) |
| Linux x64 | [DEB](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.deb) · [RPM](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.rpm) | [ZIP](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.zip) · [TAR.GZ](https://github.com/ershisiqiaomingyue/Clash-Lite/releases/download/v0.2.6/ClashLite-0.2.6-linux-x64.tar.gz) |

均含 Concord 和地理规则数据。ZIP 请完整解压。Windows 安装包未签名，macOS 应用未经 Apple 公证。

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
