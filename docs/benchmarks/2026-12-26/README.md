# Clash Lite 在 Windows 11 虚拟机上的内存占用

2026-12-26，Clash Lite 开发构建 `2026-12-26 13:44 dev`（`0e7a2e5`，ARM64）与 Concord `v0.1.1+3`（ARM64）在 Parallels Desktop 的 Windows 11 ARM64 虚拟机（Apple Silicon 4 vCPU、6 GiB RAM）上运行，使用 Argus `0.9.2` MCP（`get_process`）采样。

- **打开界面**（12 次 @ 1 Hz，启动 6 秒后）：专用工作集中位数 **40.0 MiB**（应用 23.7 + 内核 16.3，范围 39.9–40.3 MiB）；提交内存（Commit）中位数 **45.0 MiB**（27.5 + 17.5）；总工作集中位数 **107.9 MiB**。
- **关闭窗口隐藏 5 秒后**（单次，`WM_CLOSE` 触发 `gfx::trim()`）：专用工作集 **18.8 MiB**（应用 2.5 + 内核 16.3）；提交内存 **36.1 MiB**（18.6 + 17.5）；总工作集 **40.3 MiB**。
- **关闭窗口隐藏 35 秒后**（12 次 @ 1 Hz，跨过 `IDLE_RELEASE_DELAY_MS = 30s` 释放 D3D11/D2D1 设备）：专用工作集中位数 **18.6 MiB**（应用 2.3 + 内核 16.3，范围 17.4–18.7 MiB）；提交内存（Commit）中位数 **31.4 MiB**（13.9 + 17.5）；总工作集中位数 **39.2 MiB**。

[25 条原始样本（CSV）](samples.csv) 按 MiB 记录（保留 1 位小数）。仅测了一次空闲会话，不代表有负载或开启 TUN 时的峰值。

## 采样条件

- 发布配置构建 `cargo build --locked --release`（非正式发布，`0e7a2e5`），使用锁文件校验过的 Concord `v0.1.1+3`（ARM64）。
- 在独立临时目录 `app.clashlite.nsh.dev\core` 创建本地配置 `files.json` 与 `profile.yaml`，含 12 个 SOCKS5 回环节点、一个手动选择组 `PROXY`，以及常用的 `GEOSITE`（`category-ads-all` / `cn` / `geolocation-!cn`）、`GEOIP`（`private` / `cn`）和 `MATCH,PROXY` 规则，使 `concord.exe` 实际加载 `GeoSite.dat`（4.38 MB）与 `Country.mmdb`（7.65 MB）。未建立外网代理流量。
- 使用 `--local-once` 启动，指定随机空闲 `mixed-port`（本次为 `50202`），关闭自动检查更新、Geo 自动更新、首页 IP 与网站卡片、局域网共享、系统代理接管和 TUN。
- 与用户现有运行实例完全隔离（独立单实例事件 `Local\app.clashlite.nsh.dev`），采样结束后仅清理测试进程与临时目录。
- 通过 `WM_CLOSE` 关闭测试主窗（与点击右上角 × 相同路径），触发 Windows 端 `gfx::trim()`、`HeapCompact` 与 `SetProcessWorkingSetSize(-1, -1)`；30 秒空闲定时器触发后再次释放图形设备并回收工作集。

## 关于工作集、提交内存与 Geo 数据

- 加载 `GeoSite.dat` 与 `Country.mmdb` 后，`concord.exe` 专用工作集稳定在 **16.3 MiB**（提交内存 **17.5 MiB**，总工作集 **32.5 MiB**）；作为对比，若配置仅含 `MATCH,PROXY` 而未加载任何 Geo 数据，`concord.exe` 专用工作集仅为 2.6 MiB。
- 隐藏后 `SetProcessWorkingSetSize(-1, -1)` 会将 `clashlite.exe` 未触碰的私有页移出工作集至 Standby List，因此任务管理器与 Argus 显示应用专用工作集降至 **2.3 MiB**，加上内核后合计 **18.6 MiB**；进程实际保留的提交内存（Commit）合计为 **31.4 MiB**（应用 13.9 + 内核 17.5）。
- 同样通过 Win32 原生 API（`QueryWorkingSet` + `GetProcessMemoryInfo`）复核了任务管理器「进程」页「内存」列（`PrivateWS`），与 Argus `privateMemoryMiB` 误差 ≤ 0.1 MiB。

## 复算

在本目录执行以下命令：

```sh
python3 - <<'PY'
import csv, statistics
with open("samples.csv") as f:
    rows = list(csv.DictReader(f))
for phase in ("open", "tray_5s", "tray"):
    group = [r for r in rows if r["phase"] == phase]
    priv = [float(r["app_private_mib"]) + float(r["concord_private_mib"]) for r in group]
    commit = [float(r["app_commit_mib"]) + float(r["concord_commit_mib"]) for r in group]
    print(f"{phase}: n={len(group)} private_median={statistics.median(priv):.1f} MiB commit_median={statistics.median(commit):.1f} MiB")
PY
```

## 对比项来源

README Windows 图表中 Clash Verge（2.6.0）与 FlClash 的数值保留[官网 2026-12-22 的历史记录](https://github.com/ClashLite/ClashLite-web/blob/8f52eb248ae006090e836d9031efa70644b18cc9/index.html#L130-L152)（单位 MB，不同硬件与负载，仅供参考）。
