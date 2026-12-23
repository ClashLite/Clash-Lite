# Clash Lite 在 macOS 上的内存占用

2026-12-23，Clash Lite 0.6.0-beta.3（`45e80ca`）在 Apple M4、16 GiB、macOS 27.3（26C62）上运行。打开窗口时物理内存占用中位数为 **55.2 MiB**，只保留菜单栏和内核时为 **20.2 MiB**。

[24 条原始样本（CSV）](samples.csv) 按字节记录。仅测了一次空闲会话，不代表有负载时的峰值。

## 采样条件

- 用 Rust 1.100.1 执行 `cargo build --release --frozen`，使用锁文件校验过的 Concord v0.1.0+3（arm64）。
- 在独立临时目录创建本地配置，含 12 个 SOCKS5 回环节点、一个手动选择组和一条 MATCH 规则。节点只用于填充配置，未建立代理流量。使用随机回环端口，关闭自动检查更新、首页 IP 与网站卡片、局域网共享、系统代理接管和 TUN。
- 用 `--tray --local-once` 启动独立后台，确认内核端口可连接，再用同一数据目录启动窗口。窗口为 867 × 823 逻辑点。启动窗口 6 秒后开始采样，每秒一次，共 12 次。
- 结束测试实例的窗口进程，确认原后台和内核继续运行。等待 60 秒后以相同频率采样 12 次。未测试点击关窗的交互路径。
- 每次用 `proc_pid_rusage`（RUSAGE_INFO_V2）读取各进程的 `ri_phys_footprint`。将窗口、菜单栏后台及 Concord 相加，再对各状态的 12 个合计值取中位数。未计入系统 WindowServer 和其他客户端。

采样结束后，测试后台未在 8 秒内退出，已单独终止该测试后台。退出耗时不计入内存样本。

## 复算

在本目录执行以下命令。

```sh
python3 - <<'PY'
import csv, statistics
with open("samples.csv") as f:
    rows = list(csv.DictReader(f))
for phase in ("open", "tray"):
    totals = []
    for row in rows:
        if row["phase"] == phase:
            total = sum(int(row[k]) for k in ("window_bytes", "tray_bytes", "concord_bytes"))
            assert total == int(row["total_bytes"])
            totals.append(total)
    assert len(totals) == 12
    print(phase, round(statistics.median(totals) / 2**20, 1), "MiB")
PY
```

## Windows 图表来源

README 的 Windows 图表引用[官网 2026-12-22 的记录](https://github.com/ClashLite/ClashLite-web/blob/8f52eb248ae006090e836d9031efa70644b18cc9/index.html#L130-L152)。Clash Lite 0.5.6 和 Clash Verge 2.6.0 的开窗和普通托盘数据按各部分专用工作集的中位数相加，不含 Verge 独立服务。轻量模式和 FlClash 使用任务管理器单次读数。各应用负载和设置不同，未在本次 macOS 测试中复测。
