# 历史资源

## 旧版性能测试

[旧版测试记录](legacy-tests.md) 和 [GPUI 原始报告与样本](benchmarks/2026-12-16/README.md) 仅用于复核历史结果。当前 NSH 版的进程结构已变，需重新采样才能比较。

在仓库根目录复算，无需启动客户端。

```sh
python archive/benchmarks/2026-12-16/summary.py
python archive/benchmarks/2026-12-16/qos/summary.py
python archive/benchmarks/2026-12-16/retest/summary.py
```
