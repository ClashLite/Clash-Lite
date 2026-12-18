# Windows 后台转发调度对照

在同一个已运行的 Clash Lite 0.2.0 Release 实例中，仅改变 Concord v0.1.0+3 的 Windows 执行速度策略。四轮依次为默认、HighQoS、HighQoS、默认，单轮吞吐中位数为 39.88、102.38、101.00、39.83 MiB/s。恢复默认后速度回落，可重复观察到调度策略的影响。

| 策略 | 单流吞吐中位数 | 小请求 P50 | 小请求 P95 | 进程树独占内存中位数 |
| --- | ---: | ---: | ---: | ---: |
| Windows 自动调度 | 39.86 MiB/s | 16.74 ms | 31.94 ms | 36.63 MiB |
| 内核 HighQoS | 101.69 MiB/s | 15.33 ms | 16.86 ms | 36.57 MiB |

## 方法

- Windows 11 x64 build 26300，Intel Core Ultra X7 358H，16 个逻辑处理器，31.55 GiB 内存。面板已关闭，订阅含 5 个节点、4 个代理组和 127 条规则。系统代理由独立开发实例承担，不计入测试进程树。
- 测试端口 17890，目标为本地回环服务。每轮先等待 1 秒，预热 5 次，依次通过 HTTP CONNECT 新建 150 条连接各接收 1 KiB，再新建 5 条连接各接收 64 MiB。统计包含连接建立和 Python 收发开销。每种策略合并 300 个小请求和 10 个吞吐样本。
- 每轮前后各读一次主程序、守护进程、Concord 和控制台宿主的 psutil USS，合计取 4 个快照中位数。未观察到常驻内存增加。数据不能说明瞬时峰值或长期走势，也不能直接和刚关窗时的 PerfProc 均值比较。
- 在运行中的测试进程上使用与实现相同的 Windows API 切换策略。另通过真实内核启动集成测试读取新代码设置的策略。没有重启联网实例或改动系统路由。运行 `python archive/benchmarks/2026-12-16/qos/summary.py` 可从同目录样本复算。

## 适用范围

[Windows 的 HighQoS](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setprocessinformation) 让目标进程退出执行速度节流。原策略是 Windows 自动决定，未直接观察到每一时刻的实际 CPU 调频或核心分配。只对转发内核申请，保留已有显式策略。无需常驻监控线程、额外流量缓冲区或全局电源计划修改。忙时可能增加耗电，未测电池续航。

本轮对照只验证本机单流转发。没有同步复测 FlClash，不据此推断跨客户端排名、公网吞吐、TUN 性能或其他硬件上的提升幅度。
