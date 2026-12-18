# 历史资源

## 移动端图标

[mobile-icons.zip](mobile-icons.zip) 保留 Android 和 iOS 原始目录、文件名及资源元数据，共 35 个文件。桌面构建只使用 [icons](../icons/) 中的应用图标。需要开发移动端时，在仓库根目录解压到独立目录。

```sh
python -m zipfile -t archive/mobile-icons.zip
python -m zipfile -e archive/mobile-icons.zip .local/mobile-icons
```

## 旧版性能测试

[旧版测试记录](legacy-tests.md) 和 [GPUI 原始报告与样本](benchmarks/2026-12-16/README.md) 仅用于复核历史结果。当前 NSH 版的进程结构已变，需重新采样才能比较。

在仓库根目录复算，无需启动客户端。

```sh
python archive/benchmarks/2026-12-16/summary.py
python archive/benchmarks/2026-12-16/qos/summary.py
python archive/benchmarks/2026-12-16/retest/summary.py
```
