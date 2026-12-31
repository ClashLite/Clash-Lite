# Clash Lite Android 内存与滚动实测

2026-12-31 在小米 24129PN74C（Android 17，API 37）上测试 Clash Lite 0.6.3 ARM64 压缩 Dev 包，内核为 Concord v0.1.1+5。两包均使用 R8 和离线 Geo，版本码为 5。仅测这台手机和合成订阅，正式签名包与其他设备需要另测。

[55 条内存样本](samples.csv) · [机器可读摘要](summary.json) · [测试步骤及限制](../../ANDROID.md#关闭界面与大列表复测)

## 可引用的结果

| 连接 VPN 时的场景 | 优化前 | 优化后 |
| --- | ---: | ---: |
| 120 节点，重新打开首页 30 秒后 | 未采样 | 114.3 MiB |
| 120 节点，从首页返回并结束任务 | 未采样 | 45.2 MiB |
| 120 节点，先回桌面再移除任务 | 未采样 | 45.4 MiB |
| 1,200 节点，全部加载至双列末页 | 152.6 MiB | 129.2 MiB |
| 1,200 节点，移除任务后继续转发 | 113.5 MiB | 45.9 MiB |

如需展示日常场景，可并列引用 **120 节点首页 114.3 MiB、退出界面后 45.2 MiB**，注明 Android 17、Dev、VPN 已连接和 PSS 中位数。单纯切到其他应用会保留界面进程。**59.5%** 的降幅只适用于 1,200 节点移除任务后的新旧包对照。对照包已经过体积优化，两个 APK 的 6 个原生库逐字节一致。

## 采样和复算

- `before` 对应 APK 摘要前缀 `032fa096`，`after` 对应 `652d0d26`。完整 SHA-256 和包体字节数见摘要。原始数据只保留相对时间和各进程占用。
- `home` 是重新打开后的首页，`back` 是从首页返回，`home_then_remove_task` 是回桌面后再移除任务。大列表的 `offline_single`、`offline_grid` 和 `connected_grid` 均加载了 25 页，每页 48 条。大列表末页含测试驱动开销，`remove_task` 在移除任务前先退出测试驱动。开启 VPN 时只接管两款回环测试应用，复查关闭界面前后的转发和隧道编号。
- 用 ADB 读取同一 UID 下 UI 和 `:vpn` 进程的 `dumpsys meminfo`。同一组采样 5 次，首页和末页间隔 6 秒，关闭界面后间隔 5 秒。UI 已退出时 `ui_running` 为 0。先逐次合计两进程 PSS，再按构建和场景取中位数。除以 1,024 得到 MiB。各系统内存口径不同，不能直接横向排名。
- 摘要的 `pss_kib` 记录中位数和五次采样的最大值。后者不代表全程峰值。`offline_grid_1200_scroll` 记录断开 VPN 后双列末页的两轮 Perfetto 采样。帧率与内存分开采集，未验证高刷新率。

在本目录用 Python 3 复算摘要中的内存值。

```python
import csv
import json
import statistics
from pathlib import Path

groups = {}
with Path("samples.csv").open(encoding="utf-8") as f:
    for row in csv.DictReader(f):
        total = int(row["ui_pss_kib"]) + int(row["vpn_pss_kib"])
        assert total == int(row["total_pss_kib"])
        key = row["build"], row["phase"]
        groups.setdefault(key, []).append(total)

for item in json.loads(Path("summary.json").read_text(encoding="utf-8"))["pss_kib"]:
    values = groups.pop((item["build"], item["phase"]))
    assert len(values) == item["sample_count"] == 5
    assert statistics.median(values) == item["median"]
    assert max(values) == item["sample_max"]
    print(item["build"], item["phase"], f'{item["median"] / 1024:.1f} MiB')
assert not groups
```
